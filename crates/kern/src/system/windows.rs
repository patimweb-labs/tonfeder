//! Windows: Einfügen über `SendInput` (Tippen in Unicode-Stücken, Strg+V zum
//! Einfügen), die globale Taste über die Low-Level-Hooks `WH_KEYBOARD_LL` und
//! `WH_MOUSE_LL` in einem eigenen Thread mit Nachrichtenschleife. Anders als
//! unter macOS wird die Push-to-Talk-Taste vom Hook verschluckt, damit eine
//! Modifikatortaste (Alt, Strg, Win) nichts im Vordergrund auslöst.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tonfeder_domain::einstellungen::{Einfuegen, Taste};
use tonfeder_domain::ptt::Ereignis;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EnumWindows, GetForegroundWindow, GetMessageW, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, KillTimer, PeekMessageW, PostThreadMessageW, SetForegroundWindow, SetTimer,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GWL_EXSTYLE, GW_OWNER, HC_ACTION,
    KBDLLHOOKSTRUCT, LLKHF_UP, MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_QUIT, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP, WS_EX_TOOLWINDOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HHOOK, HOOKPROC};

use super::Zustellung;
use crate::protokoll;

// MARK: Einfügen

/// Prozesse, die ein künstliches Strg+V nicht annehmen: Terminals reichen das
/// Einfügen an die Shell weiter. Dort wird Zeichen für Zeichen getippt.
const TIPPEN_BEVORZUGT: &[&str] = &[
    "windowsterminal.exe",
    "windowsterminalpreview.exe",
    "conhost.exe",
    "openconsole.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wezterm.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "kitty.exe",
    "mintty.exe",
    "tabby.exe",
    "hyper.exe",
    "terminus.exe",
];

fn prozessname(hwnd: HWND) -> Option<String> {
    // SAFETY: `hwnd` ist ein Fenstergriff aus EnumWindows/GetForegroundWindow.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut puffer = [0u16; 260];
        let mut laenge = puffer.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, puffer.as_mut_ptr(), &mut laenge);
        CloseHandle(h);
        if ok == 0 || laenge == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&puffer[..laenge as usize]);
        let basis = name
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&name)
            .to_lowercase();
        Some(basis)
    }
}

fn vordergrund_app() -> Option<String> {
    // SAFETY: reine Abfrage.
    unsafe { prozessname(GetForegroundWindow()) }
}

pub fn zustellen(
    text: &str,
    art: Einfuegen,
    enter: bool,
    ziel: Option<&str>,
    zurueck: bool,
) -> Zustellung {
    let vorher = vordergrund_app();
    if let Some(id) = ziel {
        if !nach_vorn(id) {
            return Zustellung::Fehler(
                "Die Ziel-App ließ sich nicht nach vorn holen — läuft sie noch?".into(),
            );
        }
    }
    let ergebnis = zustellen_hier(text, art, enter);
    if zurueck && ziel.is_some() {
        if let Some(v) = vorher.as_deref() {
            if Some(v) != ziel {
                std::thread::sleep(Duration::from_millis(150));
                let _ = nach_vorn(v);
            }
        }
    }
    ergebnis
}

fn zustellen_hier(text: &str, art: Einfuegen, enter: bool) -> Zustellung {
    let app = vordergrund_app();
    let tippen = match art {
        Einfuegen::Tippen => true,
        Einfuegen::Einfuegen => false,
        Einfuegen::Automatisch => app
            .as_deref()
            .is_some_and(|b| TIPPEN_BEVORZUGT.contains(&b)),
    };
    protokoll!(
        "einfuegen: {} in {}",
        if tippen { "tippen" } else { "einfügen" },
        app.as_deref().unwrap_or("?")
    );
    let ergebnis = if tippen {
        tippe(text);
        Zustellung::Getippt
    } else {
        einfuegen(text)
    };
    if enter && matches!(ergebnis, Zustellung::Getippt | Zustellung::Eingefuegt) {
        std::thread::sleep(Duration::from_millis(if tippen { 60 } else { 180 }));
        taste_senden(vk_taste(VK_RETURN, false));
        taste_senden(vk_taste(VK_RETURN, true));
    }
    ergebnis
}

/// Ein Tastendruck als `SendInput` (Virtual-Key-Code). Blockiert nicht.
fn taste_senden(i: INPUT) {
    // SAFETY: gültige, vollständige Struktur.
    unsafe {
        SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
    }
}

fn vk_taste(vk: u16, oben: bool) -> INPUT {
    // SAFETY: Nullung ergibt eine gültige Struktur; die Felder werden gesetzt.
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT {
        wVk: vk,
        wScan: 0,
        dwFlags: if oben { KEYEVENTF_KEYUP } else { 0 },
        time: 0,
        dwExtraInfo: 0,
    };
    i
}

fn unicode_taste(zeichen: u16, oben: bool) -> INPUT {
    // SAFETY: wie `vk_taste`.
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT {
        wVk: 0,
        wScan: zeichen,
        dwFlags: if oben {
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
        } else {
            KEYEVENTF_UNICODE
        },
        time: 0,
        dwExtraInfo: 0,
    };
    i
}

/// Zeichen als Unicode-Ereignisse, in kleinen Stücken: Terminals verlieren
/// sonst lange Folgen oder bringen sie durcheinander.
fn tippe(text: &str) {
    let zeichen: Vec<char> = text.chars().collect();
    for stueck in zeichen.chunks(6) {
        let mut eingaben = Vec::with_capacity(stueck.len() * 2);
        for &c in stueck {
            eingaben.push(unicode_taste(c as u16, false));
            eingaben.push(unicode_taste(c as u16, true));
        }
        // SAFETY: gültige, vollständige Strukturen.
        unsafe {
            SendInput(
                eingaben.len() as u32,
                eingaben.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        std::thread::sleep(Duration::from_millis(9));
    }
}

fn ablage_lesen() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Über die Zwischenablage und Strg+V; der alte Inhalt kommt danach zurück —
/// aber nur, wenn niemand inzwischen etwas Neues kopiert hat.
fn einfuegen(text: &str) -> Zustellung {
    let alt = ablage_lesen();
    if !super::kopieren(text) {
        return Zustellung::Fehler("Die Zwischenablage ließ sich nicht beschreiben.".into());
    }
    std::thread::sleep(Duration::from_millis(40));
    for i in [
        vk_taste(VK_CONTROL, false),
        vk_taste(b'V' as u16, false),
        vk_taste(b'V' as u16, true),
        vk_taste(VK_CONTROL, true),
    ] {
        taste_senden(i);
        std::thread::sleep(Duration::from_millis(12));
    }
    if let Some(alt) = alt {
        std::thread::sleep(Duration::from_millis(600));
        if ablage_lesen().as_deref() == Some(text) {
            let _ = super::kopieren(&alt);
        }
    }
    Zustellung::Eingefuegt
}

// MARK: Ziel-App

struct FensterEintrag {
    titel: String,
    prozess: String,
    hwnd: HWND,
}

unsafe fn ist_hauptfenster(hwnd: HWND) -> bool {
    // SAFETY: alle Aufrufe sind reine Abfragen.
    unsafe {
        IsWindowVisible(hwnd) != 0
            && GetWindow(hwnd, GW_OWNER).is_null()
            && (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) == 0
    }
}

unsafe fn fenstertitel(hwnd: HWND) -> String {
    // SAFETY: `hwnd` ist ein Fenstergriff.
    unsafe {
        let laenge = GetWindowTextLengthW(hwnd);
        if laenge <= 0 {
            return String::new();
        }
        let mut puffer = vec![0u16; laenge as usize + 1];
        GetWindowTextW(hwnd, puffer.as_mut_ptr(), laenge + 1);
        String::from_utf16_lossy(&puffer[..laenge as usize])
    }
}

unsafe extern "system" fn aufzaehlen_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let liste = unsafe { &mut *(lparam as *mut Vec<FensterEintrag>) };
    // SAFETY: `ist_hauptfenster` prüft nur; die Abfragen sind sicher.
    if unsafe { ist_hauptfenster(hwnd) } {
        let titel = unsafe { fenstertitel(hwnd) };
        if !titel.is_empty() {
            if let Some(prozess) = prozessname(hwnd) {
                liste.push(FensterEintrag {
                    titel,
                    prozess,
                    hwnd,
                });
            }
        }
    }
    1
}

fn fenster_aufzaehlen() -> Vec<FensterEintrag> {
    let mut liste: Vec<FensterEintrag> = Vec::new();
    // SAFETY: der Zeiger zeigt auf `liste`, die den Aufruf überlebt.
    unsafe {
        EnumWindows(Some(aufzaehlen_proc), &mut liste as *mut _ as LPARAM);
    }
    liste
}

pub fn laufende_apps() -> Vec<(String, String)> {
    let mut aus: Vec<(String, String)> = fenster_aufzaehlen()
        .into_iter()
        .filter(|e| e.prozess != "tonfeder.exe")
        .map(|e| (e.titel, e.prozess))
        .collect();
    aus.sort_by_key(|x| x.0.to_lowercase());
    aus.dedup_by(|a, b| a.1 == b.1);
    aus
}

fn fenster_von_prozess(prozess: &str) -> Option<HWND> {
    fenster_aufzaehlen()
        .into_iter()
        .find(|e| e.prozess == prozess)
        .map(|e| e.hwnd)
}

fn alt_druecken() {
    taste_senden(vk_taste(VK_MENU, false));
    std::thread::sleep(Duration::from_millis(10));
    taste_senden(vk_taste(VK_MENU, true));
}

/// Holt das Fenster eines Prozesses nach vorn; der übliche
/// `AttachThreadInput`-Trick mit einem kurzen Alt-Druck, weil Windows sonst
/// `SetForegroundWindow` aus dem Hintergrund ignoriert.
fn nach_vorn_hwnd(hwnd: HWND) {
    // SAFETY: alle Aufrufe sind die dokumentierten Win32-Aufrufe.
    unsafe {
        let vorn = GetForegroundWindow();
        let ziel_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        let meine_tid = GetCurrentThreadId();
        let vorn_tid = if vorn.is_null() {
            0
        } else {
            GetWindowThreadProcessId(vorn, std::ptr::null_mut())
        };
        if vorn_tid != 0 && vorn_tid != meine_tid {
            AttachThreadInput(meine_tid, vorn_tid, 1);
        }
        alt_druecken();
        SetForegroundWindow(hwnd);
        if ziel_tid != meine_tid {
            AttachThreadInput(meine_tid, ziel_tid, 1);
            SetForegroundWindow(hwnd);
            AttachThreadInput(meine_tid, ziel_tid, 0);
        }
        if vorn_tid != 0 && vorn_tid != meine_tid {
            AttachThreadInput(meine_tid, vorn_tid, 0);
        }
    }
}

fn nach_vorn(prozess: &str) -> bool {
    let Some(hwnd) = fenster_von_prozess(prozess) else {
        return false;
    };
    // SAFETY: reine Abfrage.
    if unsafe { GetForegroundWindow() } == hwnd {
        return true;
    }
    nach_vorn_hwnd(hwnd);
    let ende = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < ende {
        std::thread::sleep(Duration::from_millis(40));
        // SAFETY: reine Abfrage.
        if unsafe { GetForegroundWindow() } == hwnd {
            std::thread::sleep(Duration::from_millis(120));
            return true;
        }
    }
    false
}

// MARK: Globale Taste

const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 2;
const MOD_ALT: u32 = 4;
const MOD_WIN: u32 = 8;

/// Die Windows-Abbildung der vier empfohlenen Modifikatortasten. `Fn` gibt es
/// unter Windows nicht; dafür die rechte Windows-Taste, damit die vier
/// Voreinstellungen vier verschiedene Tasten bleiben.
fn vk_der_taste(t: Taste) -> Option<i32> {
    Some(match t {
        Taste::WahlRechts => VK_RMENU as i32,
        Taste::WahlLinks => VK_LMENU as i32,
        Taste::BefehlRechts => VK_RCONTROL as i32,
        Taste::Fn => VK_RWIN as i32,
        Taste::Tastatur(c) => c as i32,
        Taste::Maus(_) => return None,
    })
}

fn ist_modifikator_vk(vk: i32) -> bool {
    matches!(
        vk as u16,
        VK_SHIFT
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_CONTROL
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_MENU
            | VK_LMENU
            | VK_RMENU
            | VK_LWIN
            | VK_RWIN
    )
}

fn vk_bit(vk: i32) -> u32 {
    match vk as u16 {
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => MOD_SHIFT,
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => MOD_CTRL,
        VK_LMENU | VK_RMENU | VK_MENU => MOD_ALT,
        VK_LWIN | VK_RWIN => MOD_WIN,
        _ => 0,
    }
}

fn ist_unten(vk: i32) -> bool {
    // SAFETY: reine Abfrage.
    unsafe { GetAsyncKeyState(vk) as u32 & 0x8000 != 0 }
}

fn modifikatoren_unten() -> u32 {
    let mut m = 0;
    if ist_unten(VK_LSHIFT as i32) || ist_unten(VK_RSHIFT as i32) {
        m |= MOD_SHIFT;
    }
    if ist_unten(VK_LCONTROL as i32) || ist_unten(VK_RCONTROL as i32) {
        m |= MOD_CTRL;
    }
    if ist_unten(VK_LMENU as i32) || ist_unten(VK_RMENU as i32) {
        m |= MOD_ALT;
    }
    if ist_unten(VK_LWIN as i32) || ist_unten(VK_RWIN as i32) {
        m |= MOD_WIN;
    }
    m
}

struct Kontext {
    taste: Taste,
    /// Geht an den Weiterleiter, nie direkt an die Oberfläche (siehe
    /// [`weiterleiter`]).
    ziel: Sender<Ereignis>,
    start: Instant,
    unten: AtomicBool,
    /// Zeit (ms ab `start`) des letzten „runter“ der eigenen Taste. Beim
    /// Halten wiederholt die Tastatur das Ereignis (Typematik) — so bemerkt
    /// der Wächter auch ein verlorenes Loslassen.
    zuletzt_ms: AtomicU64,
    /// Das letzte „runter“ der eigenen Taste wurde verschluckt. Nur dann wird
    /// auch ihr „hoch“ verschluckt. Ein „hoch“ ohne verschlucktes „runter“
    /// (etwa direkt nach „Taste aufnehmen“, das das Drücken durchlässt) muss
    /// durch: Sonst hält Windows die Taste für gedrückt, und bei einer
    /// Maustaste behält das Fenster den Mausfang — kein Klick außerhalb von
    /// Tonfeder kommt mehr an.
    geschluckt: AtomicBool,
}

/// Verschluckt das „runter“ der eigenen Taste und genau das passende „hoch“.
fn eigene_schlucken(ctx: &Kontext, unten: bool) -> bool {
    if unten {
        ctx.geschluckt.store(true, Ordering::SeqCst);
        true
    } else {
        ctx.geschluckt.swap(false, Ordering::SeqCst)
    }
}

/// So lange gilt eine gehaltene Taste ohne neues „runter“ noch als gehalten.
/// Typematik: Verzögerung höchstens 1 s, dann ~30/s.
const HALTEN_OHNE_WIEDERHOLUNG_MS: u64 = 2_000;

static TASTEN_KONTEXT: Mutex<Option<Arc<Kontext>>> = Mutex::new(None);

fn sende(ctx: &Kontext, e: Ereignis) {
    let _ = ctx.ziel.send(e);
}

/// Windows entfernt einen Low-Level-Haken still und für immer, wenn sein
/// Rückruf einmal länger als `LowLevelHooksTimeout` (höchstens 1 s) braucht.
/// Deshalb tut der Rückruf nur das Nötigste: Ereignis in einen Kanal. Ein
/// eigener Faden reicht es an die Oberfläche weiter und weckt sie — das
/// Wecken nimmt die egui-Sperre, die beim Zeichnen gehalten wird, und darf
/// den Haken nie aufhalten.
fn weiterleiter<T: Send + 'static>(
    ziel: Sender<T>,
    wecken: Arc<dyn Fn() + Send + Sync>,
) -> Sender<T> {
    let (tx, rx) = std::sync::mpsc::channel::<T>();
    let _ = std::thread::Builder::new()
        .name("tonfeder-win-wecken".into())
        .spawn(move || {
            let mut erstes = true;
            while let Ok(e) = rx.recv() {
                if erstes {
                    erstes = false;
                    protokoll!("ptt: erstes Ereignis weitergeleitet");
                }
                if ziel.send(e).is_err() {
                    break;
                }
                wecken();
            }
        });
    tx
}

/// Alle so viele ms setzt der Haken-Faden seine Haken neu (erst neu, dann alt
/// weg): ein still entfernter Haken heilt so von selbst.
const HAKEN_ERNEUERN_MS: u32 = 30_000;

/// Eine frische, leere `MSG`-Struktur; `POINT` hat kein `Default`.
fn leere_msg() -> MSG {
    // SAFETY: alles null — `GetMessageW`/`PeekMessageW` füllen die Struktur.
    unsafe { std::mem::zeroed() }
}

/// Eine laufende Nachrichtenschleife, die sich beim Loslassen sauber beendet.
struct Faden {
    stop: Arc<AtomicBool>,
    bereit: Arc<AtomicBool>,
    tid: Arc<AtomicU32>,
    faden: Option<std::thread::JoinHandle<()>>,
}

impl Faden {
    fn starten(koerper: impl FnOnce(Arc<AtomicBool>) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let bereit = Arc::new(AtomicBool::new(false));
        let tid = Arc::new(AtomicU32::new(0));
        let s = stop.clone();
        let b = bereit.clone();
        let t = tid.clone();
        let faden = std::thread::Builder::new()
            .name("tonfeder-win-haken".into())
            .spawn(move || {
                // Erst die Nachrichtenwarteschlange anlegen, dann „bereit“
                // melden: so findet `PostThreadMessageW` in `Drop` immer eine.
                let mut msg = leere_msg();
                // SAFETY: nur zum Anlegen der Warteschlange.
                unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0) };
                t.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
                b.store(true, Ordering::SeqCst);
                koerper(s);
            })
            .ok();
        Self {
            stop,
            bereit,
            tid,
            faden,
        }
    }
}

impl Drop for Faden {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(f) = self.faden.take() {
            // Kurz auf „bereit“ warten, dann die Schleife mit WM_QUIT wecken.
            for _ in 0..100 {
                if self.bereit.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let tid = self.tid.load(Ordering::SeqCst);
            if tid != 0 {
                // SAFETY: der Faden hat seine Warteschlange angelegt.
                unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0) };
            }
            let _ = f.join();
        }
    }
}

/// Verarbeitet ein Tastaturereignis aus dem Hook; `true` heißt: verschlucken.
/// `ohne_strg`: die gerade unten liegende linke Strg gehört zu AltGr und
/// zählt nicht als anderer Modifikator.
fn behandle_tastatur(ctx: &Kontext, unten: bool, vk: i32, ohne_strg: bool) -> bool {
    let ms = ctx.start.elapsed().as_millis() as u64;
    let gehalten = ctx.unten.load(Ordering::SeqCst);
    match ctx.taste {
        Taste::Maus(_) => {
            if unten && gehalten {
                sende(
                    ctx,
                    Ereignis::Tastendruck {
                        escape: vk == VK_ESCAPE as i32,
                    },
                );
            }
            false
        }
        t => {
            let eigene_vk = vk_der_taste(t);
            if Some(vk) != eigene_vk {
                if unten && gehalten {
                    let ptt_mod = eigene_vk.is_some_and(ist_modifikator_vk);
                    if ptt_mod && ist_modifikator_vk(vk) {
                        sende(ctx, Ereignis::Modifikator);
                    } else {
                        sende(
                            ctx,
                            Ereignis::Tastendruck {
                                escape: vk == VK_ESCAPE as i32,
                            },
                        );
                    }
                }
                return false;
            }
            // Die eigene Taste: verschlucken, damit Alt/Strg/Win nichts auslösen.
            if unten {
                ctx.zuletzt_ms.store(ms, Ordering::SeqCst);
            }
            if ist_modifikator_vk(vk) {
                let mut andere_mod = modifikatoren_unten() & !vk_bit(vk);
                if ohne_strg {
                    andere_mod &= !MOD_CTRL;
                }
                let andere = unten && andere_mod != 0;
                ctx.unten.store(unten, Ordering::SeqCst);
                sende(ctx, Ereignis::Taste { unten, andere, ms });
            } else if unten {
                if !gehalten {
                    ctx.unten.store(true, Ordering::SeqCst);
                    sende(
                        ctx,
                        Ereignis::Taste {
                            unten: true,
                            andere: modifikatoren_unten() != 0,
                            ms,
                        },
                    );
                }
            } else {
                ctx.unten.store(false, Ordering::SeqCst);
                sende(
                    ctx,
                    Ereignis::Taste {
                        unten: false,
                        andere: false,
                        ms,
                    },
                );
            }
            eigene_schlucken(ctx, unten)
        }
    }
}

/// Auf Tastaturen mit AltGr (etwa Deutsch) schickt Windows mit der rechten
/// Alt-Taste eine erfundene linke Strg-Taste mit diesem Scancode mit — beim
/// Drücken, Loslassen und bei jeder Wiederholung.
const ALTGR_STRG_SCAN: u32 = 0x21D;

fn ist_altgr_strg(info: &KBDLLHOOKSTRUCT) -> bool {
    info.vkCode == VK_LCONTROL as u32 && info.scanCode == ALTGR_STRG_SCAN
}

/// Nicht jede Windows-Fassung/Treiber liefert den Scancode 0x21D verlässlich
/// (per `SendInput` etwa nie). Das sichere Zeichen: die erfundene Strg kommt
/// im selben Augenblick wie die rechte Alt. So weit (ms) dürfen sie auseinander
/// liegen; ein Mensch drückt Strg und AltGr nie so knapp nacheinander.
const ALTGR_FENSTER_MS: u32 = 20;

/// Linke Strg ist gerade unten, seit dieser Ereigniszeit (`KBDLLHOOKSTRUCT::time`).
static STRG_UNTEN: AtomicBool = AtomicBool::new(false);
static STRG_ZEIT: AtomicU32 = AtomicU32::new(0);

/// Merkt sich linke Strg (runter/hoch) für [`strg_gehoert_zu_altgr`].
fn strg_merken(info: &KBDLLHOOKSTRUCT, unten: bool) {
    if info.vkCode == VK_LCONTROL as u32 {
        if unten && !STRG_UNTEN.load(Ordering::SeqCst) {
            STRG_ZEIT.store(info.time, Ordering::SeqCst);
        }
        STRG_UNTEN.store(unten, Ordering::SeqCst);
    }
}

/// Die gerade unten liegende linke Strg kam mit dieser rechten Alt (AltGr).
fn strg_gehoert_zu_altgr(zeit: u32) -> bool {
    STRG_UNTEN.load(Ordering::SeqCst)
        && zeit.wrapping_sub(STRG_ZEIT.load(Ordering::SeqCst)) <= ALTGR_FENSTER_MS
}

/// Einmal ins Protokoll, dass ein Haken überhaupt Ereignisse sieht (ohne Taste).
static HAKEN_GESEHEN: AtomicBool = AtomicBool::new(false);
/// Wie oft der Maushaken gerufen wurde (nur Zähler, kein Ort, keine Taste).
static MAUS_GESEHEN: AtomicU32 = AtomicU32::new(0);

/// Nur ein Merker — kein Protokoll im Rückruf (Dateizugriff kann dauern).
fn haken_gesehen() {
    HAKEN_GESEHEN.store(true, Ordering::SeqCst);
}

unsafe extern "system" fn tastatur_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code as u32 == HC_ACTION {
        haken_gesehen();
        // SAFETY: `lparam` zeigt für die Dauer des Aufrufs auf ein gültiges Ereignis.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let unten = (info.flags & LLKHF_UP) == 0;
        let vk = info.vkCode as i32;
        let geschluckt = {
            let Ok(guard) = TASTEN_KONTEXT.lock() else {
                return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
            };
            strg_merken(info, unten);
            match guard.as_ref() {
                // Die erfundene Strg von AltGr ist keine Taste des Nutzers:
                // nicht als „anderer Modifikator“ werten (sonst sieht jede
                // AltGr-Aufnahme wie ein Kürzel aus und startet nie, und jede
                // Wiederholung bräche sie ab). Ist AltGr die eigene Taste,
                // wird sie mit verschluckt, wie die Alt-Taste selbst. Bei
                // gehaltener AltGr gilt jede linke Strg als die erfundene.
                Some(ctx)
                    if ist_altgr_strg(info)
                        || (vk == VK_LCONTROL as i32
                            && ctx.taste == Taste::WahlRechts
                            && ctx.unten.load(Ordering::SeqCst)) =>
                {
                    // Nur das Drücken verschlucken, nie das Loslassen: Die erste
                    // erfundene Strg kann schon zu Windows durchgelaufen sein
                    // (erkannt wird AltGr erst an der folgenden Alt). Ein
                    // verschlucktes Loslassen ließe Strg für Windows dauerhaft
                    // gedrückt; ein Loslassen ohne Drücken ist harmlos.
                    ctx.taste == Taste::WahlRechts && unten
                }
                Some(ctx) => {
                    let ohne_strg = vk == VK_RMENU as i32 && strg_gehoert_zu_altgr(info.time);
                    behandle_tastatur(ctx, unten, vk, ohne_strg)
                }
                None => false,
            }
        };
        if geschluckt {
            return 1;
        }
    }
    // SAFETY: das Ereignis wird unverändert weitergereicht.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn maus_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    MAUS_GESEHEN.fetch_add(1, Ordering::Relaxed);
    if code as u32 == HC_ACTION {
        // SAFETY: `lparam` zeigt für die Dauer des Aufrufs auf ein gültiges Ereignis.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let Ok(guard) = TASTEN_KONTEXT.lock() else {
            return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        };
        let Some(ctx) = guard.as_ref() else {
            return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        };
        let Taste::Maus(knopf) = ctx.taste else {
            return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        };
        let (unten, ist_unsere) = match wparam as u32 {
            WM_MBUTTONDOWN => (true, knopf == 2),
            WM_MBUTTONUP => (false, knopf == 2),
            WM_XBUTTONDOWN => {
                let neben = (info.mouseData >> 16) as u16;
                (
                    true,
                    (neben == 1 && knopf == 3) || (neben == 2 && knopf == 4),
                )
            }
            WM_XBUTTONUP => {
                let neben = (info.mouseData >> 16) as u16;
                (
                    false,
                    (neben == 1 && knopf == 3) || (neben == 2 && knopf == 4),
                )
            }
            _ => return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) },
        };
        if ist_unsere {
            let ms = ctx.start.elapsed().as_millis() as u64;
            ctx.unten.store(unten, Ordering::SeqCst);
            sende(
                ctx,
                Ereignis::Taste {
                    unten,
                    andere: unten && modifikatoren_unten() != 0,
                    ms,
                },
            );
            if eigene_schlucken(ctx, unten) {
                return 1;
            }
        }
    }
    // SAFETY: wie oben.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub struct Tasten {
    ctx: Arc<Kontext>,
    // Nur für das Aufräumen beim Loslassen (Drop von `Faden`).
    _faden: Faden,
}

impl Tasten {
    pub fn starten(
        taste: Taste,
        ziel: Sender<Ereignis>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let ctx = Arc::new(Kontext {
            taste,
            ziel: weiterleiter(ziel, wecken),
            start: Instant::now(),
            unten: AtomicBool::new(false),
            zuletzt_ms: AtomicU64::new(0),
            geschluckt: AtomicBool::new(false),
        });
        *TASTEN_KONTEXT.lock().ok()? = Some(ctx.clone());
        let faden = Faden::starten(move |stop| {
            let mut tastatur = haken(WH_KEYBOARD_LL, Some(tastatur_proc), "Tastatur");
            let mut maus = haken(WH_MOUSE_LL, Some(maus_proc), "Maus");
            protokoll!(
                "ptt: Haken gesetzt (Tastatur: {}, Maus: {})",
                !tastatur.is_null(),
                !maus.is_null()
            );
            // SAFETY: Faden-Zeitgeber ohne Fenster; WM_TIMER kommt in diese Schleife.
            let zeitgeber = unsafe { SetTimer(std::ptr::null_mut(), 0, HAKEN_ERNEUERN_MS, None) };
            let mut gesehen = false;
            let mut takte = 0u32;
            let mut msg = leere_msg();
            loop {
                // SAFETY: `GetMessageW` holt das nächste Ereignis; 0 = WM_QUIT.
                let r = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                if r == 0 || r == -1 {
                    break;
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if msg.message == WM_TIMER {
                    // Erst die neuen Haken, dann die alten weg: keine Lücke.
                    let t = haken(WH_KEYBOARD_LL, Some(tastatur_proc), "Tastatur");
                    let m = haken(WH_MOUSE_LL, Some(maus_proc), "Maus");
                    // SAFETY: die Griffe stammen aus `SetWindowsHookExW`.
                    unsafe {
                        if !t.is_null() && !tastatur.is_null() {
                            UnhookWindowsHookEx(tastatur);
                        }
                        if !m.is_null() && !maus.is_null() {
                            UnhookWindowsHookEx(maus);
                        }
                    }
                    if !t.is_null() {
                        tastatur = t;
                    }
                    if !m.is_null() {
                        maus = m;
                    }
                    let jetzt = HAKEN_GESEHEN.load(Ordering::SeqCst);
                    takte += 1;
                    if !gesehen && takte <= 3 {
                        // Bis der Tastaturhaken etwas sah, die ersten Takte ein
                        // Lebenszeichen (nur Zähler, keine Tasten).
                        protokoll!(
                            "ptt: Haken erneuert (Tastatur gesehen: {jetzt}, Maus-Aufrufe: {})",
                            MAUS_GESEHEN.load(Ordering::Relaxed)
                        );
                    }
                    gesehen = jetzt;
                    continue;
                }
                // SAFETY: `msg` stammt aus `GetMessageW`.
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if zeitgeber != 0 {
                // SAFETY: der Zeitgeber stammt aus `SetTimer` dieses Fadens.
                unsafe { KillTimer(std::ptr::null_mut(), zeitgeber) };
            }
            if !tastatur.is_null() {
                // SAFETY: der Griff stammt aus `SetWindowsHookExW`.
                unsafe { UnhookWindowsHookEx(tastatur) };
            }
            if !maus.is_null() {
                // SAFETY: wie oben.
                unsafe { UnhookWindowsHookEx(maus) };
            }
            if let Ok(mut g) = TASTEN_KONTEXT.lock() {
                *g = None;
            }
        });
        protokoll!("ptt: Hooks für {:?} aktiv", taste);
        Some(Self { ctx, _faden: faden })
    }

    /// Ist die Taste gehalten? NICHT über `GetAsyncKeyState`: Die eigene Taste
    /// wird verschluckt und kommt deshalb nie bei Windows an — für Windows
    /// bleibt sie „oben“. Der Wächter beendete so jede Aufnahme nach ~0,8 s.
    /// Stattdessen zählt, was der Haken gesehen hat; bei Tasten zusätzlich,
    /// dass die Wiederholung beim Halten noch kommt (verlorenes Loslassen).
    pub fn unten(&self) -> Option<bool> {
        let ctx = &self.ctx;
        let gehalten = ctx.unten.load(Ordering::SeqCst);
        Some(match ctx.taste {
            Taste::Maus(_) => gehalten,
            _ => {
                let jetzt = ctx.start.elapsed().as_millis() as u64;
                let zuletzt = ctx.zuletzt_ms.load(Ordering::SeqCst);
                gehalten && jetzt.saturating_sub(zuletzt) <= HALTEN_OHNE_WIEDERHOLUNG_MS
            }
        })
    }
}

// MARK: Taste aufnehmen

struct LauscherKontext {
    /// Geht an den Weiterleiter (siehe [`weiterleiter`]).
    ziel: Sender<Option<Taste>>,
    fertig: AtomicBool,
}

static LAUSCHER_KONTEXT: Mutex<Option<Arc<LauscherKontext>>> = Mutex::new(None);

fn taste_aus_vk(vk: i32) -> Taste {
    match vk as u16 {
        VK_RMENU => Taste::WahlRechts,
        VK_LMENU => Taste::WahlLinks,
        VK_RCONTROL => Taste::BefehlRechts,
        VK_RWIN => Taste::Fn,
        _ => Taste::Tastatur(vk as u16),
    }
}

unsafe extern "system" fn lauscher_tastatur_proc(
    code: i32,
    _wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code as u32 == HC_ACTION {
        haken_gesehen();
        // SAFETY: `lparam` zeigt für die Dauer des Aufrufs auf ein gültiges Ereignis.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let oben = (info.flags & LLKHF_UP) != 0;
        let vk = info.vkCode as i32;
        // Mit Blick auf den echten Zustand: ein verpasstes Loslassen (etwa
        // vor dem Start des Lauschers) darf nichts verfälschen.
        let strg_wartet = STRG_UNTEN.load(Ordering::SeqCst) && ist_unten(VK_LCONTROL as i32);
        strg_merken(info, !oben);
        // Linke Strg wird erst gemeldet, wenn klar ist, dass sie nicht die
        // erfundene Strg von AltGr war (sonst würde „Linke Strg“ statt
        // „Rechte Alt“ aufgenommen): beim Loslassen oder bei der nächsten Taste.
        let gefunden = if ist_altgr_strg(info) {
            None
        } else if vk == VK_LCONTROL as i32 {
            (oben && strg_wartet).then_some(Some(taste_aus_vk(vk)))
        } else if oben {
            None
        } else if vk == VK_RMENU as i32 && strg_wartet && strg_gehoert_zu_altgr(info.time) {
            Some(Some(Taste::WahlRechts))
        } else if strg_wartet {
            Some(Some(taste_aus_vk(VK_LCONTROL as i32)))
        } else if vk == VK_ESCAPE as i32 {
            Some(None)
        } else {
            Some(Some(taste_aus_vk(vk)))
        };
        if let Some(gefunden) = gefunden {
            let Ok(guard) = LAUSCHER_KONTEXT.lock() else {
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, _wparam, lparam) };
            };
            if let Some(ctx) = guard.as_ref() {
                if !ctx.fertig.swap(true, Ordering::SeqCst) {
                    let _ = ctx.ziel.send(gefunden);
                }
            }
        }
    }
    // SAFETY: nichts wird verschluckt, nur beobachtet.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, _wparam, lparam) }
}

unsafe extern "system" fn lauscher_maus_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code as u32 == HC_ACTION {
        // SAFETY: `lparam` zeigt für die Dauer des Aufrufs auf ein gültiges Ereignis.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let knopf = match wparam as u32 {
            WM_MBUTTONDOWN => Some(2u16),
            WM_XBUTTONDOWN => {
                let neben = (info.mouseData >> 16) as u16;
                Some(if neben == 1 { 3 } else { 4 })
            }
            _ => None,
        };
        if let Some(knopf) = knopf {
            let Ok(guard) = LAUSCHER_KONTEXT.lock() else {
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
            };
            if let Some(ctx) = guard.as_ref() {
                ctx.fertig.store(true, Ordering::SeqCst);
                let _ = ctx.ziel.send(Some(Taste::Maus(knopf)));
            }
        }
    }
    // SAFETY: nichts wird verschluckt.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub struct Lauscher {
    // Nur für das Aufräumen beim Loslassen (Drop von `Faden`).
    _faden: Faden,
}

impl Lauscher {
    pub fn starten(
        ziel: Sender<Option<Taste>>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let ctx = Arc::new(LauscherKontext {
            ziel: weiterleiter(ziel, wecken),
            fertig: AtomicBool::new(false),
        });
        *LAUSCHER_KONTEXT.lock().ok()? = Some(ctx.clone());
        let faden = Faden::starten(move |stop| {
            let tastatur = haken(
                WH_KEYBOARD_LL,
                Some(lauscher_tastatur_proc),
                "Lauscher-Tastatur",
            );
            let maus = haken(WH_MOUSE_LL, Some(lauscher_maus_proc), "Lauscher-Maus");
            protokoll!(
                "ptt: Lauscher-Haken aktiv (Tastatur: {}, Maus: {})",
                !tastatur.is_null(),
                !maus.is_null()
            );
            let mut msg = leere_msg();
            loop {
                let fertig = ctx.fertig.load(Ordering::SeqCst);
                if fertig || stop.load(Ordering::SeqCst) {
                    break;
                }
                // SAFETY: `GetMessageW` blockiert bis zum nächsten Ereignis.
                let r = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                if r == 0 || r == -1 {
                    break;
                }
                // SAFETY: `msg` stammt aus `GetMessageW`.
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if !tastatur.is_null() {
                // SAFETY: der Griff stammt aus `SetWindowsHookExW`.
                unsafe { UnhookWindowsHookEx(tastatur) };
            }
            if !maus.is_null() {
                // SAFETY: wie oben.
                unsafe { UnhookWindowsHookEx(maus) };
            }
            if let Ok(mut g) = LAUSCHER_KONTEXT.lock() {
                *g = None;
            }
        });
        Some(Self { _faden: faden })
    }
}

/// Legt einen Low-Level-Haken an. Mit dem Modulgriff der eigenen EXE statt
/// `null` (manche Windows-Fassungen lehnen `null` bei globalen Haken ab) und
/// mit Protokoll, falls Windows ablehnt — vorher blieb ein Fehlschlag stumm.
fn haken(art: i32, proc_: HOOKPROC, was: &str) -> HHOOK {
    // SAFETY: `null` liefert den Griff der laufenden EXE.
    let modul = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: `proc_` ist eine `extern "system"`-Funktion dieses Moduls.
    let h = unsafe { SetWindowsHookExW(art, proc_, modul, 0) };
    if h.is_null() {
        // SAFETY: liest nur den letzten Fehler dieses Fadens.
        let fehler = unsafe { GetLastError() };
        protokoll!("ptt: Haken {was} abgelehnt (Fehler {fehler})");
    }
    h
}

// MARK: Raw Input der Fensterschicht

/// winit meldet beim Bau der Ereignisschleife Raw Input für Maus und Tastatur
/// an (`DeviceEvents::WhenFocused`, eframe ändert das nicht). Solange das gilt,
/// rief Windows unsere Low-Level-Haken im selben Prozess nie auf: weder
/// Push-to-Talk noch „Taste aufnehmen“ sahen eine Taste — obwohl die Haken
/// gesetzt waren (nachgestellt in der CI mit der echten App). Gleicher Befund
/// und gleiche Lösung bei Tauri (tao, `device_event_filter`). egui braucht
/// die Geräteereignisse nicht (Tasten kommen über `WM_KEYDOWN`), also abmelden.
pub fn rohe_eingabe_abmelden() {
    use windows_sys::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE};
    // HID: Seite „Generic Desktop“ (1), Maus (2), Tastatur (6).
    let geraete = [
        RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: RIDEV_REMOVE,
            hwndTarget: std::ptr::null_mut(),
        },
        RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_REMOVE,
            hwndTarget: std::ptr::null_mut(),
        },
    ];
    // SAFETY: gültiges Feld, Größe passend.
    let ok = unsafe {
        RegisterRawInputDevices(
            geraete.as_ptr(),
            geraete.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        )
    };
    if ok == 0 {
        // SAFETY: liest nur den letzten Fehler dieses Fadens.
        let fehler = unsafe { GetLastError() };
        protokoll!("ptt: Raw Input nicht abgemeldet (Fehler {fehler})");
    } else {
        protokoll!("ptt: Raw Input der Fensterschicht abgemeldet");
    }
}

// MARK: Systemisches

pub fn freigabe() -> bool {
    // Windows braucht keine Bedienungshilfen-Freigabe.
    true
}

pub fn freigabe_anfragen() -> Result<(), String> {
    Ok(())
}

pub fn mikrofon_einstellungen() {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", "ms-settings:privacy-microphone"])
        .spawn();
}

/// Rückgabewert von `GetTimeZoneInformation` für Sommerzeit (windows-sys
/// kennt nur `TIME_ZONE_ID_INVALID`).
const TZ_SOMMER: u32 = 2;

// MARK: Systemton (WASAPI-Loopback)

pub(crate) fn systemton_hinweis() -> Option<&'static str> {
    None
}

/// Öffnet Ausgabegeräte als Eingang: cpal schaltet auf WASAPI damit Loopback
/// ein (cpal 0.18, `AUDCLNT_STREAMFLAGS_LOOPBACK`), aufgenommen wird also, was
/// der Rechner abspielt.
///
/// - Mit `geraet` genau dieses Gerät (Echo-Filter nur für die Boxen); fehlt es,
///   die Standardausgabe.
/// - Ohne `geraet` ALLE Ausgabegeräte, gemischt — wie der globale Tap auf dem
///   Mac. Sonst hört der Mitschnitt nichts, wenn etwa Teams über das Headset
///   (Kommunikationsgerät) ausgibt und die Standardausgabe die Boxen sind.
///
/// Der Lesefaden hält die Auswahl aktuell: fällt ein Gerät aus oder stellt
/// Windows sein Format um (Beginn eines Anrufs), öffnet er es neu; neu
/// angesteckte Geräte kommen dazu. Was dabei fehlt, wird Stille, damit die
/// Referenz des Echo-Filters im Takt bleibt.
pub(crate) fn systemton_oeffnen(
    geteilt: &std::sync::Arc<std::sync::Mutex<super::SystemtonPuffer>>,
    geraet: Option<&str>,
    ersatz_erlaubt: bool,
) -> Result<super::SystemtonStrom, String> {
    if let Some(name) = geraet.filter(|_| !ersatz_erlaubt) {
        super::ausgang_pruefen(name, super::ausgabegeraet_suchen(name), ersatz_erlaubt)?;
    }
    if let Ok(mut g) = geteilt.lock() {
        // Die Quellen rechnen selbst auf 16 kHz um; hier kommt fertig Gemischtes an.
        g.umrechner = None;
    }
    let ziel = geteilt.clone();
    let geraet = geraet.map(str::to_string);
    let faden = super::LeseFaden::starten("systemton-mischen", move |stopp, bereit| {
        loopbacks_lesen(geraet.as_deref(), &ziel, &stopp, &bereit);
    })?;
    Ok(super::SystemtonStrom::Faden(faden))
}

/// So oft wird nachgesehen, ob Geräte dazukamen, fehlen oder neu zu öffnen sind.
const GERAETE_TAKT: Duration = Duration::from_secs(2);

/// Dasselbe, solange ein Gerät auf das Wiederöffnen wartet.
const GERAETE_TAKT_OFFEN: Duration = Duration::from_millis(500);

/// Liefert so lange kein einziges Gerät, gilt der Systemton als ausgefallen.
const OHNE_GERAET_MAX: Duration = Duration::from_secs(15);

/// Die Geräte, die jetzt laufen sollen, mit ihrer festen Kennung.
fn gewuenschte_geraete(geraet: Option<&str>) -> Vec<(String, cpal::Device)> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = super::mikrofon_host();
    let mut liste: Vec<cpal::Device> = match geraet {
        Some(name) => super::ausgabegeraet_suchen(name).into_iter().collect(),
        None => host
            .output_devices()
            .map(|g| g.collect())
            .unwrap_or_default(),
    };
    if liste.is_empty() {
        liste.extend(host.default_output_device());
    }
    liste
        .into_iter()
        .filter_map(|d| Some((d.id().ok()?.to_string(), d)))
        .collect()
}

/// Ein laufender Loopback; endet mit dem Verlassen.
struct Loopback {
    id: String,
    name: String,
    _loopback: cpal::Stream,
    /// Spielt Stille, damit der Loopback auch ohne Ton liefert.
    _stille: Option<cpal::Stream>,
    puffer: Arc<Mutex<super::SystemtonPuffer>>,
    /// Nummer im Mischer und der Anker, mit dem sie angelegt wurde.
    quelle: Option<(usize, Instant)>,
    /// Fürs Protokoll (nur Zahlen): Proben und Spitze seit der letzten Meldung.
    anzahl: usize,
    spitze: f32,
}

impl Loopback {
    fn oeffnen(id: &str, d: &cpal::Device) -> Result<Loopback, String> {
        let name = geraetename(d).unwrap_or_else(|| "?".into());
        let puffer = Arc::new(Mutex::new(super::SystemtonPuffer::default()));
        let loopback = loopback_oeffnen(d, &puffer).map_err(|f| format!("{name}: {f}"))?;
        let stille = stille_oeffnen(d, &puffer)
            .map_err(|f| crate::protokoll!("systemton: {name}: keine Stille ({f})"))
            .ok();
        crate::protokoll!("systemton: Loopback auf {name}");
        Ok(Loopback {
            id: id.into(),
            name,
            _loopback: loopback,
            _stille: stille,
            puffer,
            quelle: None,
            anzahl: 0,
            spitze: -120.0,
        })
    }

    /// Gibt die neuen Proben an den Mischer; `Err`, wenn der Strom tot ist.
    fn abgeben(&mut self, mischer: &mut super::zeitachse::Zeitmischer) -> Result<(), String> {
        let (neu, start, fehler) = match self.puffer.lock() {
            Ok(mut g) => (std::mem::take(&mut g.proben), g.start, g.fehler.take()),
            Err(_) => return Err("Puffer gesperrt".into()),
        };
        self.anzahl += neu.len();
        self.spitze = self.spitze.max(super::spitze_db(&neu));
        if let Some(start) = start {
            // Neuer Anker (erste Daten oder lange Lücke): neue Quelle.
            let nummer = match self.quelle {
                Some((n, s)) if s == start => n,
                alt => {
                    if let Some((n, _)) = alt {
                        mischer.entfernen(n);
                    }
                    let n = mischer.aufnehmen(start);
                    self.quelle = Some((n, start));
                    n
                }
            };
            mischer.zufuegen(nummer, &neu);
        }
        fehler.map_or(Ok(()), Err)
    }

    fn melden(&mut self) {
        crate::protokoll!(
            "systemton: {}: {} Proben, Spitze {:.0} dB",
            self.name,
            self.anzahl,
            self.spitze
        );
        self.anzahl = 0;
        self.spitze = -120.0;
    }
}

/// Läuft im Lesefaden: hält die Loopbacks offen und mischt sie alle 20 ms.
fn loopbacks_lesen(
    geraet: Option<&str>,
    ziel: &Mutex<super::SystemtonPuffer>,
    stopp: &AtomicBool,
    bereit: &Sender<Result<(), String>>,
) {
    let t0 = Instant::now();
    let mut mischer = super::zeitachse::Zeitmischer::neu(t0, super::TARGET_RATE);
    let mut versuche = super::zeitachse::Wiederversuche::default();
    let mut laufend: Vec<Loopback> = Vec::new();
    let mut letzter_fehler = None;
    let mut gemeldet = t0;
    let mut gesehen: Option<Instant> = None;
    let mut zuletzt_da = t0;
    let mut bereit_gemeldet = false;
    let mut offen = false;

    while !stopp.load(Ordering::SeqCst) {
        let takt = if offen {
            GERAETE_TAKT_OFFEN
        } else {
            GERAETE_TAKT
        };
        if gesehen.is_none_or(|t| t.elapsed() >= takt) {
            let soll = gewuenschte_geraete(geraet);
            // Leer heißt meist nur: Windows baut gerade um. Dann nichts schließen.
            if !soll.is_empty() {
                laufend.retain(|l| {
                    let bleibt = soll.iter().any(|(id, _)| *id == l.id);
                    if !bleibt {
                        crate::protokoll!("systemton: {} ist weg", l.name);
                        if let Some((n, _)) = l.quelle {
                            mischer.entfernen(n);
                        }
                    }
                    bleibt
                });
            }
            for (id, d) in &soll {
                if laufend.iter().any(|l| l.id == *id) || !versuche.faellig(id, Instant::now()) {
                    continue;
                }
                match Loopback::oeffnen(id, d) {
                    Ok(l) => {
                        laufend.push(l);
                        if !bereit_gemeldet {
                            bereit_gemeldet = true;
                            let _ = bereit.send(Ok(()));
                        }
                    }
                    Err(f) => {
                        crate::protokoll!("systemton: {f}");
                        versuche.gescheitert(id, Instant::now());
                        letzter_fehler = Some(f);
                    }
                }
            }
            if !bereit_gemeldet {
                let _ = bereit.send(Err(letzter_fehler
                    .unwrap_or_else(|| "Kein Ausgabegerät für den Systemton gefunden.".into())));
                return;
            }
            offen = soll
                .iter()
                .any(|(id, _)| !laufend.iter().any(|l| l.id == *id));
            gesehen = Some(Instant::now());
        }

        laufend.retain_mut(|l| {
            let Err(f) = l.abgeben(&mut mischer) else {
                if l.quelle
                    .is_some_and(|(_, s)| s.elapsed() >= OHNE_GERAET_MAX)
                {
                    versuche.gelungen(&l.id);
                }
                return true;
            };
            crate::protokoll!("systemton: {} ausgefallen ({f}), öffne neu", l.name);
            versuche.gescheitert(&l.id, Instant::now());
            offen = true;
            if let Some((n, _)) = l.quelle {
                mischer.entfernen(n);
            }
            false
        });
        let jetzt = Instant::now();
        if !laufend.is_empty() {
            zuletzt_da = jetzt;
        }
        let gemischt = mischer.mischen(jetzt);
        if let Ok(mut g) = ziel.lock() {
            g.start = Some(t0);
            g.proben.extend(gemischt);
            if zuletzt_da.elapsed() >= OHNE_GERAET_MAX && g.fehler.is_none() {
                g.fehler = Some("Der Systemton ist ausgefallen.".into());
            }
        }
        if gemeldet.elapsed() >= Duration::from_secs(15) {
            gemeldet = jetzt;
            laufend.iter_mut().for_each(Loopback::melden);
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    for l in &mut laufend {
        let _ = l.abgeben(&mut mischer);
        l.melden();
    }
    if let Ok(mut g) = ziel.lock() {
        g.proben.extend(mischer.abschliessen());
    }
}

fn geraetename(d: &cpal::Device) -> Option<String> {
    use cpal::traits::DeviceTrait;
    d.description().ok().map(|b| b.name().trim().to_string())
}

/// Ein Loopback-Strom auf `d`, der in `puffer` (16 kHz mono, mit Anker) schreibt.
fn loopback_oeffnen(
    d: &cpal::Device,
    puffer: &std::sync::Arc<std::sync::Mutex<super::SystemtonPuffer>>,
) -> Result<cpal::Stream, String> {
    use cpal::traits::{DeviceTrait, StreamTrait};
    let config = d
        .default_output_config()
        .map_err(|e| format!("Das Ausgabegerät meldet kein nutzbares Format ({e})."))?;
    let rate = config.sample_rate();
    let kanaele = config.channels() as usize;
    crate::protokoll!(
        "systemton: {} — {kanaele} Kanäle, {rate} Hz, {:?}",
        geraetename(d).unwrap_or_else(|| "?".into()),
        config.sample_format()
    );
    if let Ok(mut g) = puffer.lock() {
        g.umrechner = Some(super::Umrechner::neu(rate, super::TARGET_RATE));
    }
    let sc: cpal::StreamConfig = config.into();
    macro_rules! bauen {
        ($t:ty) => {{
            let ziel = puffer.clone();
            let f = puffer.clone();
            d.build_input_stream(
                sc.clone(),
                move |daten: &[$t], info: &cpal::InputCallbackInfo| {
                    let ns = info.timestamp().capture.as_nanos();
                    super::systemton_anhaengen_zeittreu(
                        daten,
                        Duration::from_nanos(u64::try_from(ns).unwrap_or(0)),
                        Instant::now(),
                        &ziel,
                        kanaele,
                        rate,
                    )
                },
                move |e: cpal::Error| strom_meldung(&e, &f),
                None,
            )
            .map_err(|e| format!("Der Systemton ließ sich nicht öffnen ({e})."))
        }};
    }
    let strom = match config.sample_format() {
        cpal::SampleFormat::F32 => bauen!(f32),
        cpal::SampleFormat::I16 => bauen!(i16),
        cpal::SampleFormat::I32 => bauen!(i32),
        cpal::SampleFormat::U16 => bauen!(u16),
        cpal::SampleFormat::I8 => bauen!(i8),
        cpal::SampleFormat::U8 => bauen!(u8),
        f => {
            return Err(format!(
                "Das Audioformat des Ausgabegeräts wird nicht unterstützt ({f:?})."
            ))
        }
    }?;
    strom
        .play()
        .map_err(|e| format!("Der Systemton ließ sich nicht starten ({e})."))?;
    Ok(strom)
}

/// Meldung eines Stroms: nur was ihn wirklich beendet, gilt als Fehler.
fn strom_meldung(e: &cpal::Error, puffer: &Mutex<super::SystemtonPuffer>) {
    if !super::strom_ist_tot(e.kind()) {
        return;
    }
    if let Ok(mut g) = puffer.lock() {
        g.fehler = Some(e.to_string());
    }
}

/// Ein Ausgabestrom, der nur Stille spielt (hält den Loopback am Laufen).
/// Stirbt er, meldet er das über `puffer`: beide Ströme werden neu geöffnet.
fn stille_oeffnen(
    d: &cpal::Device,
    puffer: &Arc<Mutex<super::SystemtonPuffer>>,
) -> Result<cpal::Stream, String> {
    use cpal::traits::{DeviceTrait, StreamTrait};
    let config = d.default_output_config().map_err(|e| e.to_string())?;
    let sc: cpal::StreamConfig = config.into();
    macro_rules! bauen {
        ($t:ty) => {{
            let f = puffer.clone();
            d.build_output_stream(
                sc.clone(),
                |daten: &mut [$t], _| {
                    for v in daten.iter_mut() {
                        *v = <$t as cpal::Sample>::EQUILIBRIUM;
                    }
                },
                move |e: cpal::Error| strom_meldung(&e, &f),
                None,
            )
            .map_err(|e| e.to_string())
        }};
    }
    let strom = match config.sample_format() {
        cpal::SampleFormat::F32 => bauen!(f32),
        cpal::SampleFormat::I16 => bauen!(i16),
        cpal::SampleFormat::I32 => bauen!(i32),
        cpal::SampleFormat::U16 => bauen!(u16),
        cpal::SampleFormat::I8 => bauen!(i8),
        cpal::SampleFormat::U8 => bauen!(u8),
        f => return Err(format!("{f:?}")),
    }?;
    strom.play().map_err(|e| e.to_string())?;
    Ok(strom)
}

/// Verschiebung der Ortszeit gegen UTC in Sekunden (inkl. Sommerzeit).
pub fn ortsversatz() -> i64 {
    // SAFETY: `info` wird von `GetTimeZoneInformation` gefüllt.
    let mut info: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let art = unsafe { GetTimeZoneInformation(&mut info) };
    if art == 0xFFFF_FFFF {
        return 0;
    }
    let zusatz = if art == TZ_SOMMER {
        info.DaylightBias
    } else {
        info.StandardBias
    };
    // `Bias` ist die Differenz in Minuten von Ortszeit zu UTC (UTC = Ort + Bias),
    // der Versatz von UTC zur Ortszeit ist also −(Bias + Zusatz).
    -i64::from(info.Bias + zusatz) * 60
}

fn autostart_schluessel() -> Result<winreg::RegKey, String> {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map(|(k, _)| k)
        .map_err(|f| f.to_string())
}

pub fn beim_anmelden() -> bool {
    autostart_schluessel()
        .and_then(|k| {
            k.get_value::<String, _>("Tonfeder")
                .map_err(|f| f.to_string())
        })
        .is_ok()
}

pub fn beim_anmelden_setzen(an: bool) -> Result<(), String> {
    let k = autostart_schluessel()?;
    if an {
        let ich = std::env::current_exe().map_err(|f| f.to_string())?;
        k.set_value("Tonfeder", &ich.to_string_lossy().into_owned())
            .map_err(|f| f.to_string())
    } else {
        k.delete_value("Tonfeder").map_err(|f| f.to_string())
    }
}

/// Einmal beim Start: übernimmt den Run-Wert aus der DictaFlow-Zeit. Gibt es den
/// alten Wert, wird er gelöscht und der neue (mit aktuellem Programmpfad) gesetzt —
/// der Autostart bleibt also an. Fehler nur protokolliert.
pub fn autostart_uebernehmen() {
    let k = match autostart_schluessel() {
        Ok(k) => k,
        Err(_) => return,
    };
    if k.get_value::<String, _>("DictaFlow").is_ok() {
        let _ = k.delete_value("DictaFlow");
        if let Err(f) = beim_anmelden_setzen(true) {
            protokoll!("autostart: Übernahme fehlgeschlagen ({f})");
        }
    }
}

/// Windows kennt kein Dock-Symbol, das wir steuern; das Fenster lebt über das
/// Tray-Symbol weiter.
pub fn im_dock(_zeigen: bool) {}

pub fn fensterknoepfe(_fenster: &dyn raw_window_handle::HasWindowHandle, _kopf: f64, _einzug: f64) {
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kontext(taste: Taste) -> (Kontext, std::sync::mpsc::Receiver<Ereignis>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = Kontext {
            taste,
            ziel: tx,
            start: Instant::now(),
            unten: AtomicBool::new(false),
            zuletzt_ms: AtomicU64::new(0),
            geschluckt: AtomicBool::new(false),
        };
        (ctx, rx)
    }

    #[test]
    fn hoch_ohne_geschlucktes_runter_geht_durch() {
        // „Taste aufnehmen“ ließ das Drücken durch; das Loslassen darf dann
        // nicht verschluckt werden (sonst bleibt der Mausfang beim Fenster).
        let (ctx, _rx) = kontext(Taste::Maus(4));
        assert!(!eigene_schlucken(&ctx, false));
        assert!(eigene_schlucken(&ctx, true));
        assert!(eigene_schlucken(&ctx, false));
        assert!(!eigene_schlucken(&ctx, false));
    }

    #[test]
    fn eigene_taste_wird_paarweise_verschluckt() {
        let f8 = 0x77;
        let (ctx, rx) = kontext(Taste::Tastatur(f8 as u16));
        // Loslassen ohne Drücken: durchlassen, aber der Zustandsmaschine melden.
        assert!(!behandle_tastatur(&ctx, false, f8, false));
        assert!(matches!(
            rx.try_recv(),
            Ok(Ereignis::Taste { unten: false, .. })
        ));
        assert!(behandle_tastatur(&ctx, true, f8, false));
        assert!(behandle_tastatur(&ctx, true, f8, false), "Wiederholung");
        assert!(behandle_tastatur(&ctx, false, f8, false));
    }
}

// MARK: Programme (Mithören)
//
// Prozess-Loopback (Windows 10 2004+): `ActivateAudioInterfaceAsync` auf dem
// virtuellen Gerät `VAD\Process_Loopback` mit der PID eines Programms liefert
// einen `IAudioClient`, der nur dessen Ton (samt Kindprozessen) aufnimmt.
// Dasselbe `windows`-Crate in derselben Fassung nutzt cpal für WASAPI.

mod programme {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use ::windows::core::{Interface, PWSTR};
    use ::windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use ::windows::Win32::Media::Audio::{
        eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
        IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
        AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
        DEVICE_STATE_ACTIVE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVE_FORMAT_PCM,
    };
    use ::windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
    };
    use ::windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, BLOB, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use ::windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use ::windows::Win32::System::Threading::{
        CreateEventW, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use ::windows::Win32::System::Variant::VT_BLOB;

    use tonfeder_domain::mithoeren::Programm;

    use super::super::{LeseFaden, SystemtonPuffer, SystemtonStrom};

    /// Format, um das Tonfeder bittet; Windows wandelt (AUTOCONVERTPCM).
    const RATE: u32 = 48_000;
    const KANAELE: u16 = 2;

    fn text(e: ::windows::core::Error) -> String {
        e.message().to_string()
    }

    /// Schließt ein Handle beim Verlassen.
    struct Griff(HANDLE);
    impl Drop for Griff {
        fn drop(&mut self) {
            // SAFETY: das Handle gehört diesem Griff.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Programmdatei (nur der Name, kleingeschrieben) eines Prozesses.
    fn prozess_datei(pid: u32) -> Option<String> {
        // SAFETY: nur lesender Zugriff; das Handle schließt `Griff`.
        let h = Griff(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
        let mut puffer = [0u16; 1024];
        let mut laenge = puffer.len() as u32;
        // SAFETY: `puffer` fasst `laenge` Zeichen.
        unsafe {
            QueryFullProcessImageNameW(
                h.0,
                PROCESS_NAME_WIN32,
                PWSTR(puffer.as_mut_ptr()),
                &mut laenge,
            )
        }
        .ok()?;
        let pfad = String::from_utf16_lossy(&puffer[..laenge as usize]);
        pfad.rsplit(['\\', '/'])
            .next()
            .map(|d| d.to_ascii_lowercase())
    }

    /// Alle Prozesse als (PID, Eltern-PID, Datei).
    fn prozessliste() -> Vec<(u32, u32, String)> {
        // SAFETY: Schnappschuss der Prozessliste; das Handle schließt `Griff`.
        let Ok(schnapp) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        let schnapp = Griff(schnapp);
        let mut aus = Vec::new();
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: `e` hat die richtige Größe.
        let mut weiter = unsafe { Process32FirstW(schnapp.0, &mut e) }.is_ok();
        while weiter {
            let n = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            aus.push((
                e.th32ProcessID,
                e.th32ParentProcessID,
                String::from_utf16_lossy(&e.szExeFile[..n]),
            ));
            // SAFETY: wie oben.
            weiter = unsafe { Process32NextW(schnapp.0, &mut e) }.is_ok();
        }
        aus
    }

    /// PIDs mit einer Audiositzung auf einem aktiven Ausgabegerät.
    fn sitzungs_pids() -> ::windows::core::Result<Vec<u32>> {
        // SAFETY: COM für diesen Faden; doppeltes Initialisieren ist harmlos.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let aufzaehler: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let geraete = aufzaehler.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let eigene = std::process::id();
            let mut pids = Vec::new();
            for i in 0..geraete.GetCount()? {
                let Ok(geraet) = geraete.Item(i) else {
                    continue;
                };
                let Ok(verwalter) = geraet.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                else {
                    continue;
                };
                let Ok(sitzungen) = verwalter.GetSessionEnumerator() else {
                    continue;
                };
                for j in 0..sitzungen.GetCount()? {
                    let Ok(s) = sitzungen.GetSession(j) else {
                        continue;
                    };
                    let Ok(s2) = s.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    // S_OK (0) heißt: die Systemklänge — die zählen nicht.
                    if s2.IsSystemSoundsSession().0 == 0 {
                        continue;
                    }
                    if let Ok(pid) = s2.GetProcessId() {
                        if pid != 0 && pid != eigene && !pids.contains(&pid) {
                            pids.push(pid);
                        }
                    }
                }
            }
            Ok(pids)
        }
    }

    /// Programme mit einer Audiositzung, je Programmdatei einmal.
    pub(crate) fn programme() -> Vec<Programm> {
        let pids = match sitzungs_pids() {
            Ok(p) => p,
            Err(f) => {
                crate::protokoll!("programme: {}", text(f));
                return Vec::new();
            }
        };
        let mut aus: Vec<Programm> = Vec::new();
        for pid in pids {
            let Some(datei) = prozess_datei(pid) else {
                continue;
            };
            if !aus.iter().any(|p| p.kennung == datei) {
                aus.push(Programm {
                    name: super::super::exe_anzeige(&datei),
                    kennung: datei,
                });
            }
        }
        aus
    }

    /// Die Wurzel des Programms `kennung`, das gerade eine Audiositzung hat.
    fn ziel_pid(kennung: &str) -> Option<u32> {
        let liste = prozessliste();
        let sitzung = sitzungs_pids()
            .ok()?
            .into_iter()
            .find(|&pid| prozess_datei(pid).as_deref() == Some(kennung))?;
        Some(super::super::wurzel_prozess(&liste, sitzung))
    }

    #[::windows::core::implement(IActivateAudioInterfaceCompletionHandler)]
    struct Fertig(Sender<::windows::core::Result<IAudioClient>>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Fertig_Impl {
        fn ActivateCompleted(
            &self,
            vorgang: ::windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>,
        ) -> ::windows::core::Result<()> {
            let ergebnis = vorgang.ok().and_then(|v| {
                let mut hr = ::windows::core::HRESULT::default();
                let mut schnittstelle = None;
                // SAFETY: liest das Ergebnis der abgeschlossenen Aktivierung.
                unsafe { v.GetActivateResult(&mut hr, &mut schnittstelle)? };
                hr.ok()?;
                schnittstelle
                    .ok_or_else(|| {
                        ::windows::core::Error::from_hresult(::windows::core::HRESULT(-1))
                    })?
                    .cast::<IAudioClient>()
            });
            let _ = self.0.send(ergebnis);
            Ok(())
        }
    }

    /// Aktiviert einen Prozess-Loopback-Client für `pid` samt Kindprozessen.
    fn client_fuer(pid: u32) -> Result<IAudioClient, String> {
        let mut parameter = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        let variante = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                            pBlobData: &mut parameter as *mut AUDIOCLIENT_ACTIVATION_PARAMS
                                as *mut u8,
                        },
                    },
                }),
            },
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let fertig: IActivateAudioInterfaceCompletionHandler = Fertig(tx).into();
        // SAFETY: `variante` und `parameter` leben, bis die Antwort da ist.
        unsafe {
            ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&variante),
                &fertig,
            )
        }
        .map_err(text)?;
        let ergebnis = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "Windows hat den Programm-Ton nicht freigegeben.".to_string())?;
        drop(variante);
        ergebnis.map_err(text)
    }

    /// Hört nur dem Programm `kennung` (Programmdatei) zu.
    pub(crate) fn programm_oeffnen(
        geteilt: &Arc<Mutex<SystemtonPuffer>>,
        kennung: &str,
    ) -> Result<SystemtonStrom, String> {
        let pid = ziel_pid(kennung).ok_or_else(|| {
            format!(
                "{} spielt gerade nichts ab. Starte die Wiedergabe und versuch es noch einmal.",
                super::super::exe_anzeige(kennung)
            )
        })?;
        crate::protokoll!("programm: {kennung}, Wurzel-PID {pid}");
        if let Ok(mut g) = geteilt.lock() {
            g.umrechner = Some(super::super::Umrechner::neu(
                RATE,
                super::super::TARGET_RATE,
            ));
        }
        let g = Arc::clone(geteilt);
        let faden = LeseFaden::starten("programm-lesen", move |stopp, bereit| {
            if let Err(f) = lesen(pid, &g, &stopp, &bereit) {
                let _ = bereit.send(Err(f));
            }
        })?;
        Ok(SystemtonStrom::Faden(faden))
    }

    /// Läuft im Lesefaden: öffnet den Client, meldet `bereit` und liest, bis
    /// `stopp` gesetzt ist.
    fn lesen(
        pid: u32,
        geteilt: &Arc<Mutex<SystemtonPuffer>>,
        stopp: &AtomicBool,
        bereit: &Sender<Result<(), String>>,
    ) -> Result<(), String> {
        // SAFETY: COM für diesen Faden.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let client = client_fuer(pid)?;
        let block = KANAELE * 2;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: KANAELE,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: `format` lebt während des Aufrufs; das Ereignis schließt `Griff`.
        let (aufnahme, ereignis) = unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    200_000, // 20 ms in 100-ns-Einheiten
                    0,
                    &format,
                    None,
                )
                .map_err(text)?;
            let ereignis = Griff(CreateEventW(None, false, false, None).map_err(text)?);
            client.SetEventHandle(ereignis.0).map_err(text)?;
            let aufnahme: IAudioCaptureClient = client.GetService().map_err(text)?;
            client.Start().map_err(text)?;
            (aufnahme, ereignis)
        };
        let _ = bereit.send(Ok(()));
        while !stopp.load(Ordering::SeqCst) {
            // SAFETY: wartet höchstens 100 ms auf das eigene Ereignis.
            if unsafe { WaitForSingleObject(ereignis.0, 100) } != WAIT_OBJECT_0 {
                continue;
            }
            loop {
                // SAFETY: Paket lesen und sofort freigeben; `daten` gilt bis dahin.
                let paket = unsafe { aufnahme.GetNextPacketSize() }.map_err(text)?;
                if paket == 0 {
                    break;
                }
                let mut daten: *mut u8 = std::ptr::null_mut();
                let mut rahmen = 0u32;
                let mut flags = 0u32;
                unsafe { aufnahme.GetBuffer(&mut daten, &mut rahmen, &mut flags, None, None) }
                    .map_err(text)?;
                let n = rahmen as usize * usize::from(KANAELE);
                let proben: Vec<i16> =
                    if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || daten.is_null() {
                        vec![0; n]
                    } else {
                        // SAFETY: `daten` zeigt auf `rahmen` Rahmen im erbetenen Format.
                        unsafe { std::slice::from_raw_parts(daten as *const i16, n) }.to_vec()
                    };
                unsafe { aufnahme.ReleaseBuffer(rahmen) }.map_err(text)?;
                super::super::systemton_anhaengen(&proben, geteilt, usize::from(KANAELE), RATE);
            }
        }
        // SAFETY: Strom anhalten; COM-Objekte geben sich beim Verlassen frei.
        unsafe {
            let _ = client.Stop();
        }
        if let Ok(mut g) = geteilt.lock() {
            let rest = g
                .umrechner
                .as_mut()
                .map(super::super::Umrechner::abschliessen)
                .unwrap_or_default();
            g.proben.extend(rest);
        }
        drop(ereignis);
        Ok(())
    }
}

pub(crate) use programme::{programm_oeffnen, programme};
