//! Linux: Einfügen über die Zwischenablage und Umschalt+Einfg — gedrückt von
//! einer eigenen virtuellen Tastatur (uinput) oder wtype/ydotool/xdotool —, die
//! Push-to-Talk-Taste über evdev (`/dev/input`) — das Desktop-Portal
//! (GlobalShortcuts) bleibt als Fallback, wenn kein Gerät lesbar ist. Wayland
//! erlaubt keiner App, fremde Fenster zu steuern; dafür braucht es einen dieser
//! Wege.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arboard::{GetExtLinux, LinuxClipboardKind, SetExtLinux};
use tonfeder_domain::einstellungen::{Einfuegen, Taste};
use tonfeder_domain::ptt::{Ereignis, PortalStand};

pub(crate) use super::linux_programme::{programm_oeffnen, programme};
use super::Zustellung;
use crate::protokoll;

#[path = "linux_evdev.rs"]
mod linux_evdev;
#[path = "linux_tastatur.rs"]
mod linux_tastatur;
use linux_evdev as evdev_tasten;
use linux_tastatur::Druck;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sitzung {
    Wayland,
    X11,
    Unbekannt,
}

fn sitzung() -> Sitzung {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => Sitzung::Wayland,
        Ok("x11") => Sitzung::X11,
        _ if std::env::var_os("WAYLAND_DISPLAY").is_some() => Sitzung::Wayland,
        _ if std::env::var_os("DISPLAY").is_some() => Sitzung::X11,
        _ => Sitzung::Unbekannt,
    }
}

/// Läuft die App in einem Flatpak? `FLATPAK_ID` setzt Flatpak, und die
/// Datei `/.flatpak-info` existiert nur im Sandbox.
fn im_flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists()
}

/// Rein entscheidend: die Programmzeile, mit der ein Host-Werkzeug aufgerufen
/// wird. Im Flatpak läuft es nicht im Sandbox, also kommt `flatpak-spawn --host`
/// davor. Ohne Flatpak wird das Werkzeug direkt aufgerufen.
fn aufruf(name: &str, flatpak: bool) -> Vec<String> {
    if flatpak {
        vec![
            "flatpak-spawn".to_string(),
            "--host".to_string(),
            name.to_string(),
        ]
    } else {
        vec![name.to_string()]
    }
}

/// Baut den Befehl für ein Host-Werkzeug (im Flatpak über `flatpak-spawn --host`).
fn befehl(name: &str) -> Command {
    let zeile = aufruf(name, im_flatpak());
    let mut c = Command::new(&zeile[0]);
    c.args(&zeile[1..]);
    c
}

fn finden(name: &str) -> Option<PathBuf> {
    if im_flatpak() {
        // Im Sandbox liegt das Werkzeug auf dem Host; `command -v` dort fragen.
        let ok = Command::new("flatpak-spawn")
            .args(["--host", "sh", "-c", &format!("command -v {name}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        return ok.then(|| PathBuf::from(name));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Das Werkzeug, das tippen kann. wtype geht nur unter wlroots/KDE, nicht unter
/// GNOME; ydotool überall (braucht seinen Dienst `ydotoold`).
fn tipper() -> Option<&'static str> {
    match sitzung() {
        Sitzung::Wayland => {
            let gnome = std::env::var("XDG_CURRENT_DESKTOP")
                .map(|d| d.to_lowercase().contains("gnome"))
                .unwrap_or(false);
            let wtype = (!gnome && finden("wtype").is_some()).then_some("wtype");
            wtype.or_else(|| finden("ydotool").is_some().then_some("ydotool"))
        }
        Sitzung::X11 => finden("xdotool").is_some().then_some("xdotool"),
        Sitzung::Unbekannt => None,
    }
}

const TERMINALS: &[&str] = &[
    "terminal",
    "konsole",
    "kitty",
    "alacritty",
    "wezterm",
    "foot",
    "tilix",
    "ghostty",
    "xterm",
    "terminator",
];

/// Fensterklasse des aktiven Fensters, soweit das System sie verrät (X11).
fn aktives_fenster() -> Option<String> {
    finden("xdotool")?;
    let aus = befehl("xdotool")
        .args(["getactivewindow", "getwindowclassname"])
        .output()
        .ok()?;
    aus.status
        .success()
        .then(|| String::from_utf8_lossy(&aus.stdout).trim().to_lowercase())
}

pub fn zustellen(
    text: &str,
    art: Einfuegen,
    enter: bool,
    _ziel: Option<&str>,
    _zurueck: bool,
) -> Zustellung {
    let tippen = match art {
        Einfuegen::Tippen => true,
        Einfuegen::Einfuegen => false,
        // Unter Wayland verrät kein Werkzeug verlässlich das aktive Fenster
        // (xdotool sieht nur XWayland). Umschalt+Einfg geht auch in Terminals.
        Einfuegen::Automatisch => {
            sitzung() == Sitzung::X11
                && aktives_fenster().is_some_and(|k| TERMINALS.iter().any(|t| k.contains(t)))
        }
    };
    let getippt = tippen
        && match tipper().map(|name| tippe(name, text)) {
            Some(Ok(())) => true,
            Some(Err(f)) => {
                protokoll!("einfuegen: tippen ging nicht ({f}), nehme die Zwischenablage");
                false
            }
            None => false,
        };
    let ergebnis = if getippt {
        Zustellung::Getippt
    } else {
        einfuegen(text)
    };
    protokoll!("einfuegen: {ergebnis:?}");
    if enter && matches!(ergebnis, Zustellung::Getippt | Zustellung::Eingefuegt) {
        std::thread::sleep(Duration::from_millis(120));
        if let Err(f) = druecken(Druck::Enter) {
            protokoll!("einfuegen: Enter ging nicht ({f})");
        }
    }
    ergebnis
}

/// Drückt eine Taste im Fenster mit dem Fokus. Unter Wayland zuerst über die
/// eigene virtuelle Tastatur: sie braucht weder `ydotoold` noch ein Protokoll
/// des Desktops, nur Schreibzugriff auf `/dev/uinput`.
fn druecken(druck: Druck) -> Result<(), String> {
    let mut grund = String::new();
    if sitzung() != Sitzung::X11 {
        match linux_tastatur::druecken(druck) {
            Ok(()) => return Ok(()),
            Err(f) => grund = format!("/dev/uinput: {f}; "),
        }
    }
    let name = tipper().ok_or_else(|| format!("{grund}kein Werkzeug gefunden"))?;
    match befehl(name).args(druck.argumente(name)).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{grund}{name} endete mit {s}")),
        Err(f) => Err(format!("{grund}{name} startet nicht: {f}")),
    }
}

fn tippe(name: &str, text: &str) -> Result<(), String> {
    let mut c = befehl(name);
    match name {
        "wtype" => c.args(["--delay", "8", "--"]).arg(text),
        "ydotool" => c.arg("type").arg("--").arg(text),
        _ => c
            .args(["type", "--delay", "8", "--clearmodifiers", "--"])
            .arg(text),
    };
    match c.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{name} endete mit {s} — läuft ydotoold?")),
        Err(f) => Err(format!("{name} startet nicht: {f}")),
    }
}

fn ablage_lesen(art: LinuxClipboardKind) -> Option<String> {
    arboard::Clipboard::new()
        .ok()?
        .get()
        .clipboard(art)
        .text()
        .ok()
}

fn ablage_setzen(art: LinuxClipboardKind, text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set().clipboard(art).text(text.to_string()))
        .is_ok()
}

/// Legt einen leeren Text in die Markierung statt sie zu löschen: Eine leere
/// Markierung füllt Klipper (KDE) sofort wieder mit dem letzten Text. Der
/// Vermerk „nicht in den Verlauf“ hält ihn auch hiervon fern.
fn markierung_leeren() {
    let geleert = arboard::Clipboard::new().and_then(|mut c| {
        c.set()
            .clipboard(LinuxClipboardKind::Primary)
            .exclude_from_history()
            .text(String::new())
    });
    if let Err(f) = geleert {
        protokoll!("einfuegen: die Markierung ließ sich nicht leeren ({f})");
    }
}

/// Umschalt+Einfg fügt überall ein, auch in Terminals (dort ist Strg+V ein
/// Steuerzeichen). Manche Terminals nehmen dabei die Markierung statt der
/// Zwischenablage — deshalb liegt der Text kurz in beiden.
fn einfuegen(text: &str) -> Zustellung {
    ueber_ablage(text, || druecken(Druck::Einfuegen))
}

/// Legt den Text ab, lässt `druecken` einfügen und räumt danach auf. Die
/// Zwischenablage bekommt ihren alten Inhalt zurück, die Markierung wird immer
/// geleert: Ist die mittlere Maustaste die Push-to-Talk-Taste, fügt schon ihr
/// Klick die Markierung ein — mit altem Inhalt stünde der vor jedem Diktat.
fn ueber_ablage(text: &str, druecken: impl FnOnce() -> Result<(), String>) -> Zustellung {
    let alt = ablage_lesen(LinuxClipboardKind::Clipboard);
    if !super::kopieren(text) {
        return Zustellung::Fehler("Die Zwischenablage ließ sich nicht beschreiben.".into());
    }
    if !ablage_setzen(LinuxClipboardKind::Primary, text) {
        protokoll!("einfuegen: die Markierung ließ sich nicht setzen");
    }
    std::thread::sleep(Duration::from_millis(40));
    if let Err(f) = druecken() {
        protokoll!("einfuegen: {f}");
        markierung_leeren();
        return Zustellung::Zwischenablage;
    }
    std::thread::sleep(Duration::from_millis(600));
    // Nur anfassen, wenn niemand inzwischen etwas Neues kopiert oder markiert hat.
    if ablage_lesen(LinuxClipboardKind::Primary).as_deref() == Some(text) {
        markierung_leeren();
    }
    if let Some(alt) = alt {
        if ablage_lesen(LinuxClipboardKind::Clipboard).as_deref() == Some(text) {
            ablage_setzen(LinuxClipboardKind::Clipboard, &alt);
        }
    }
    Zustellung::Eingefuegt
}

pub fn freigabe() -> bool {
    evdev_tasten::freigabe()
}

/// Linux: den Nutzer in die Gruppe „input“ aufnehmen, damit Tonfeder die
/// Geräte unter `/dev/input` lesen darf. Danach ist Ab- und wieder Anmelden
/// nötig. Im Flatpak läuft `pkexec` über `flatpak-spawn --host`.
pub fn freigabe_anfragen() -> Result<(), String> {
    let benutzer = std::env::var("USER").unwrap_or_else(|_| {
        // SAFETY: getpwuid liefert einen statischen, gültigen Zeiger; der Name
        // wird sofort kopiert, bevor ein weiterer Aufruf ihn überschreibt.
        unsafe {
            let pwd = libc::getpwuid(libc::geteuid());
            if pwd.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr((*pwd).pw_name)
                    .to_string_lossy()
                    .into_owned()
            }
        }
    });
    let mut zeile = aufruf("pkexec", im_flatpak());
    zeile.extend(["usermod", "-aG", "input", &benutzer].map(str::to_string));
    let status = Command::new(&zeile[0])
        .args(&zeile[1..])
        .stdin(Stdio::null())
        .status()
        .map_err(|f| format!("pkexec startet nicht: {f}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Die Freigabe wurde nicht erteilt (abgebrochen oder fehlgeschlagen).".into())
    }
}

pub fn mikrofon_einstellungen() {
    for p in ["gnome-control-center", "systemsettings", "pavucontrol"] {
        if finden(p).is_some() {
            let mut c = befehl(p);
            if p == "gnome-control-center" {
                c.arg("sound");
            }
            let _ = c.stdin(Stdio::null()).spawn();
            return;
        }
    }
}

// MARK: Systemton (PipeWire-Monitor)

/// Auf Linux gibt es den Systemton über PipeWire; `None` = verfügbar.
pub(crate) fn systemton_hinweis() -> Option<&'static str> {
    None
}

/// Der Monitor des Standard-Sinks (PipeWire nennt ihn `default_sink`), als
/// Eingabegerät gesucht — der Rückfall, wenn kein Gerät gewählt ist oder das
/// gewählte fehlt.
fn standard_monitor(host: &cpal::Host) -> Result<cpal::Device, String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    host.input_devices()
        .map_err(|e| format!("Keine Eingabegeräte gefunden ({e})."))?
        .find(|d| {
            d.description()
                .ok()
                .map(|b| b.name().to_string())
                .as_deref()
                == Some("default_sink")
        })
        .ok_or_else(|| "Der Systemton-Monitor (PipeWire) wurde nicht gefunden.".to_string())
}

/// Öffnet den Monitor eines Ausgabegeräts als Eingabegerät. Das
/// PipeWire-Backend von cpal (Feature `pipewire`) meldet Sinks als „Duplex“
/// und setzt beim Öffnen eines Eingangsstroms darauf `STREAM_CAPTURE_SINK`
/// (cpal `host/pipewire/device.rs`), was genau den Monitor dieses Sinks
/// aufnimmt (Loopback). Ohne Gerät (oder wenn das gewählte fehlt) wird der
/// Standard-Sink namens `default_sink` genommen. Unter Flatpak braucht es dazu
/// `--socket=pulseaudio` und `--filesystem=xdg-run/pipewire-0` (beides im
/// Flatpak-Manifest `packaging/linux/com.patimweb.Tonfeder.yml` gesetzt).
pub(crate) fn systemton_oeffnen(
    geteilt: &std::sync::Arc<std::sync::Mutex<super::SystemtonPuffer>>,
    geraet: Option<&str>,
    ersatz_erlaubt: bool,
) -> Result<super::SystemtonStrom, String> {
    use cpal::traits::{DeviceTrait, StreamTrait};
    let host = super::mikrofon_host();
    let mut ersatz = false;
    let device = match geraet {
        Some(name) => {
            match super::ausgang_pruefen(name, super::ausgabegeraet_suchen(name), ersatz_erlaubt)? {
                Some(d) => d,
                None => {
                    ersatz = true;
                    standard_monitor(&host)?
                }
            }
        }
        None => standard_monitor(&host)?,
    };
    if ersatz {
        let gefallen = device
            .description()
            .ok()
            .map(|b| b.name().trim().to_string())
            .unwrap_or_else(|| "Standardausgabe".into());
        crate::protokoll!(
            "systemton: {} fehlt, nehme {gefallen}",
            geraet.unwrap_or_default()
        );
    }
    let config = device
        .default_input_config()
        .map_err(|e| format!("Der Monitor meldet kein nutzbares Format ({e})."))?;
    let rate = config.sample_rate();
    let kanaele = config.channels() as usize;
    if let Ok(mut g) = geteilt.lock() {
        g.umrechner = Some(super::Umrechner::neu(rate, super::TARGET_RATE));
    }
    let sc: cpal::StreamConfig = config.into();
    let ziel = geteilt.clone();
    let bei_fehler = move |f: cpal::Error| {
        crate::protokoll!("systemton: Stromfehler {f}");
    };
    macro_rules! bauen {
        ($t:ty) => {{
            let ziel = ziel.clone();
            device
                .build_input_stream(
                    sc.clone(),
                    move |d: &[$t], _| super::systemton_anhaengen(d, &ziel, kanaele, rate),
                    bei_fehler,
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
                "Das Audioformat des Monitors wird nicht unterstützt ({f:?})."
            ))
        }
    }?;
    strom
        .play()
        .map_err(|e| format!("Der Systemton ließ sich nicht starten ({e})."))?;
    Ok(super::SystemtonStrom::Cpal(strom))
}

/// Verschiebung der Ortszeit gegen UTC in Sekunden (inkl. Sommerzeit).
pub fn ortsversatz() -> i64 {
    let jetzt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    // SAFETY: `localtime_r` füllt das übergebene `tm` und liest nur `jetzt`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&jetzt, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff
}

/// Wohin das Portal seine Ereignisse schickt. Es gibt nur EINE Sitzung je
/// Programmlauf: Jede neue Sitzung öffnet beim Desktop einen neuen Dialog, und
/// alte Sitzungen liefen früher weiter und schickten doppelte Ereignisse.
struct PortalZiel {
    ziel: Sender<Ereignis>,
    wecken: Arc<dyn Fn() + Send + Sync>,
}

static PORTAL_ZIEL: Mutex<Option<PortalZiel>> = Mutex::new(None);
static PORTAL_STAND: Mutex<PortalStand> = Mutex::new(PortalStand::Aus);
/// Nummer der laufenden Sitzung; eine neue Nummer beendet die alte.
static PORTAL_NUMMER: AtomicU64 = AtomicU64::new(0);
static PORTAL_LAEUFT: AtomicBool = AtomicBool::new(false);

fn stand_setzen(neu: PortalStand) {
    if let Ok(mut g) = PORTAL_STAND.lock() {
        *g = neu;
    }
    if let Ok(g) = PORTAL_ZIEL.lock() {
        if let Some(z) = g.as_ref() {
            (z.wecken)();
        }
    }
}

pub fn portal_stand() -> PortalStand {
    PORTAL_STAND
        .lock()
        .map(|g| g.clone())
        .unwrap_or(PortalStand::Aus)
}

/// Push-to-Talk-Taste. Nutzt evdev, wenn ein Gerät lesbar ist; sonst (kein
/// Lesezugriff und keine Freigabe) das Desktop-Portal wie bisher.
pub struct Tasten {
    evdev: Option<evdev_tasten::Tasten>,
}

impl Tasten {
    pub fn starten(
        taste: Taste,
        ziel: Sender<Ereignis>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        if freigabe() {
            // Der Mittelklick fügt die Markierung ein, auch beim ersten Diktat.
            if taste == Taste::Maus(2) {
                markierung_leeren();
            }
            return evdev_tasten::Tasten::starten(taste, ziel, wecken)
                .map(|evdev| Self { evdev: Some(evdev) });
        }
        // Portal-Fallback: die Taste vergibt der Desktop im Dialog — nur wenn
        // der Nutzer das ausdrücklich gewählt hat (sonst Freigabe-Karte).
        if !KURZBEFEHL_ERLAUBT.load(Ordering::SeqCst) {
            return Some(Self { evdev: None });
        }
        *PORTAL_ZIEL.lock().ok()? = Some(PortalZiel { ziel, wecken });
        if !PORTAL_LAEUFT.load(Ordering::SeqCst) {
            portal_starten();
        }
        Some(Self { evdev: None })
    }

    pub fn unten(&self) -> Option<bool> {
        self.evdev.as_ref().and_then(|e| e.unten())
    }
}

impl Drop for Tasten {
    /// Die Portal-Sitzung bleibt (sonst fragte der Desktop beim nächsten
    /// Einschalten erneut); nur die Ereignisse gehen ins Leere. Bei evdev
    /// beendet der Drop den Lesefaden.
    fn drop(&mut self) {
        if self.evdev.is_none() {
            if let Ok(mut g) = PORTAL_ZIEL.lock() {
                *g = None;
            }
        }
    }
}

/// „Taste aufnehmen“ über evdev: erste Taste oder Maustaste ab der mittleren;
/// Esc meldet `None`, Links-/Rechtsklick wird ignoriert.
pub struct Lauscher {
    // Nur zum Aufräumen gehalten (Drop beendet den Lesefaden).
    _innen: evdev_tasten::Lauscher,
}

impl Lauscher {
    pub fn starten(
        ziel: Sender<Option<Taste>>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        // Ohne lesbare Geräte (Portal-Fallback) lässt sich keine Taste aufnehmen.
        if !freigabe() {
            return None;
        }
        evdev_tasten::Lauscher::starten(ziel, wecken).map(|_innen| Lauscher { _innen })
    }
}

/// „Erneut fragen“: alte Sitzung beenden, neue mit neuem Dialog.
static KURZBEFEHL_ERLAUBT: AtomicBool = AtomicBool::new(false);

pub fn kurzbefehl_erlauben(an: bool) {
    KURZBEFEHL_ERLAUBT.store(an, Ordering::SeqCst);
}

pub fn portal_neu_fragen() {
    portal_starten();
}

fn portal_starten() {
    let nummer = PORTAL_NUMMER.fetch_add(1, Ordering::SeqCst) + 1;
    PORTAL_LAEUFT.store(true, Ordering::SeqCst);
    stand_setzen(PortalStand::Fragt);
    let gestartet = std::thread::Builder::new()
        .name("portal-taste".into())
        .spawn(move || portal(nummer));
    if gestartet.is_err() {
        PORTAL_LAEUFT.store(false, Ordering::SeqCst);
        stand_setzen(PortalStand::Fehlt("Thread startet nicht".into()));
    }
}

fn portal(nummer: u64) {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        stand_setzen(PortalStand::Fehlt("keine Laufzeit".into()));
        PORTAL_LAEUFT.store(false, Ordering::SeqCst);
        return;
    };
    let aktuell = move || PORTAL_NUMMER.load(Ordering::SeqCst) == nummer;
    let start = Instant::now();
    let ergebnis = rt.block_on(async {
        // Ohne Flatpak kennt das Portal die App nur über diese Anmeldung —
        // erst dann merkt sich der Desktop die Taste über Neustarts hinweg.
        if let Ok(id) = ashpd::AppID::try_from("com.patimweb.Tonfeder") {
            if let Err(f) = ashpd::register_host_app(id).await {
                protokoll!("portal: App-Anmeldung nicht möglich ({f})");
            }
        }
        let gs = GlobalShortcuts::new().await?;
        let sitzung = gs.create_session().await?;
        let runter = gs.receive_activated().await?.map(|_| true);
        let hoch = gs.receive_deactivated().await?.map(|_| false);
        let antwort = gs
            .bind_shortcuts(
                &sitzung,
                &[NewShortcut::new("diktat", "Diktieren (halten)")],
                None,
            )
            .await?
            .response();
        if !aktuell() {
            return Ok(());
        }
        let gebunden = match antwort {
            Ok(a) => a
                .shortcuts()
                .first()
                .map(|s| s.trigger_description().to_owned()),
            Err(f) => {
                protokoll!("portal: Dialog ohne Taste beendet ({f})");
                None
            }
        };
        match gebunden {
            Some(t) => {
                protokoll!("portal: globale Taste angemeldet ({t})");
                let taste = (!t.trim().is_empty()).then_some(t);
                stand_setzen(PortalStand::Bereit { taste });
            }
            None => {
                stand_setzen(PortalStand::OhneTaste);
                return Ok(());
            }
        }
        let mut alles = futures_util::stream::select(runter, hoch);
        loop {
            let naechstes = tokio::time::timeout(Duration::from_millis(500), alles.next()).await;
            if !aktuell() {
                break;
            }
            let unten = match naechstes {
                Ok(Some(u)) => u,
                Ok(None) => break,
                Err(_) => continue,
            };
            let ms = start.elapsed().as_millis() as u64;
            if let Ok(g) = PORTAL_ZIEL.lock() {
                if let Some(z) = g.as_ref() {
                    if z.ziel
                        .send(Ereignis::Taste {
                            unten,
                            andere: false,
                            ms,
                        })
                        .is_ok()
                    {
                        (z.wecken)();
                    }
                }
            }
        }
        let _ = sitzung.close().await;
        Ok::<(), ashpd::Error>(())
    });
    if !aktuell() {
        return;
    }
    PORTAL_LAEUFT.store(false, Ordering::SeqCst);
    if let Err(f) = ergebnis {
        protokoll!("portal: keine globale Taste ({f}) — tonfeder --toggle benutzen");
        stand_setzen(PortalStand::Fehlt(f.to_string()));
    }
}

pub fn fensterknoepfe(_fenster: &dyn raw_window_handle::HasWindowHandle, _kopf: f64, _einzug: f64) {
}

#[allow(dead_code)]
fn _schreiben(mut w: impl Write) {
    let _ = w.flush();
}

/// Unter Wayland darf keine App fremde Fenster nach vorn holen.
pub fn laufende_apps() -> Vec<(String, String)> {
    Vec::new()
}

/// Öffnet eine Datei oder einen Ordner mit dem Standardprogramm des Hosts.
pub fn oeffnen(pfad: &std::path::Path) {
    let _ = befehl("xdg-open").arg(pfad).spawn();
}

fn autostart() -> PathBuf {
    let basis = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    basis.join("autostart/tonfeder.desktop")
}

/// Merker für den Autostart-Wunsch im Sandbox. Das Portal schreibt den Autostart
/// auf den Host; der Sandbox bleibt das Ergebnis verborgen, also merkt sich die
/// App den gewählten Zustand selbst.
fn autostart_markierung() -> PathBuf {
    let basis = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    basis.join("tonfeder/autostart")
}

/// Einmal beim Start: übernimmt die Autostart-Einträge aus der DictaFlow-Zeit.
/// Existiert die alte Desktop-Datei oder die alte Markierung, werden sie gelöscht
/// und die neuen geschrieben — der Autostart bleibt also an. Fehler nur protokolliert.
pub fn autostart_uebernehmen() {
    let basis = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    let alt_desktop = basis.join("autostart/dictaflow.desktop");
    let alt_markierung = basis.join("dictaflow/autostart");
    if alt_desktop.exists() || alt_markierung.exists() {
        let _ = std::fs::remove_file(&alt_desktop);
        let _ = std::fs::remove_file(&alt_markierung);
        if let Err(f) = beim_anmelden_setzen(true) {
            protokoll!("autostart: Übernahme fehlgeschlagen ({f})");
        }
    }
}

pub fn beim_anmelden() -> bool {
    if im_flatpak() {
        autostart_markierung().exists()
    } else {
        autostart().exists()
    }
}

pub fn beim_anmelden_setzen(an: bool) -> Result<(), String> {
    if !im_flatpak() {
        let pfad = autostart();
        if !an {
            return match std::fs::remove_file(&pfad) {
                Err(f) if f.kind() != std::io::ErrorKind::NotFound => Err(f.to_string()),
                _ => Ok(()),
            };
        }
        let ich = std::env::current_exe().map_err(|f| f.to_string())?;
        if let Some(eltern) = pfad.parent() {
            std::fs::create_dir_all(eltern).map_err(|f| f.to_string())?;
        }
        let inhalt = format!(
            "[Desktop Entry]\nType=Application\nName=Tonfeder\nExec={}\nIcon=com.patimweb.Tonfeder\nX-GNOME-Autostart-enabled=true\n",
            ich.display()
        );
        return std::fs::write(&pfad, inhalt).map_err(|f| f.to_string());
    }

    // Im Flatpak übernimmt das Portal den Autostart; `~/.config/autostart` im
    // Sandbox würde nichts bewirken.
    let markierung = autostart_markierung();
    if !an {
        return match std::fs::remove_file(&markierung) {
            Err(f) if f.kind() != std::io::ErrorKind::NotFound => Err(f.to_string()),
            _ => Ok(()),
        };
    }
    if let Some(eltern) = markierung.parent() {
        std::fs::create_dir_all(eltern).map_err(|f| f.to_string())?;
    }
    std::fs::write(&markierung, b"").map_err(|f| f.to_string())?;
    std::thread::Builder::new()
        .name("autostart-portal".into())
        .spawn(autostart_portal)
        .map_err(|f| f.to_string())?;
    Ok(())
}

/// Fragt das Background-Portal, Tonfeder bei der Anmeldung zu starten. Der
/// Aufruf blockiert, bis das Portal geantwortet hat; er läuft auf eigenem Thread.
fn autostart_portal() {
    use ashpd::desktop::background::Background;
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let ergebnis = rt.block_on(async {
        Background::request()
            .reason("Tonfeder bei der Anmeldung starten")
            .auto_start(true)
            .send()
            .await?
            .response()?;
        Ok::<(), ashpd::Error>(())
    });
    if let Err(f) = ergebnis {
        protokoll!("autostart: Portal nicht erreichbar ({f})");
    }
}

/// Linux kennt kein Dock-Symbol, das wir steuern.
pub fn im_dock(_zeigen: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Überschreibt nur die Markierung. Aussagekräftig in einer KDE-Sitzung.
    #[test]
    #[ignore = "braucht eine Sitzung mit Klipper (KDE)"]
    fn klipper_fuellt_die_markierung_nicht_nach() {
        assert!(ablage_setzen(LinuxClipboardKind::Primary, "altes Diktat"));
        std::thread::sleep(Duration::from_secs(1));
        markierung_leeren();
        std::thread::sleep(Duration::from_secs(2));
        let rest = ablage_lesen(LinuxClipboardKind::Primary);
        assert_eq!(rest.unwrap_or_default(), "");
    }

    /// Überschreibt Zwischenablage und Markierung der Sitzung.
    #[test]
    #[ignore = "braucht eine eigene Wayland- oder X11-Sitzung"]
    fn das_diktat_bleibt_nicht_in_der_markierung() {
        use LinuxClipboardKind::{Clipboard, Primary};
        assert!(ablage_setzen(Clipboard, "kopiert"));
        assert!(ablage_setzen(Primary, "altes Diktat"));
        for text in ["eins", "zwei"] {
            let z = ueber_ablage(text, || {
                assert_eq!(ablage_lesen(Clipboard).as_deref(), Some(text));
                assert_eq!(ablage_lesen(Primary).as_deref(), Some(text));
                Ok(())
            });
            assert_eq!(z, Zustellung::Eingefuegt);
            // Zeit für Klipper, eine geleerte Markierung wieder zu füllen.
            std::thread::sleep(Duration::from_secs(1));
            assert_eq!(ablage_lesen(Primary).unwrap_or_default(), "");
            assert_eq!(ablage_lesen(Clipboard).as_deref(), Some("kopiert"));
        }
        let z = ueber_ablage("drei", || Err("geht nicht".into()));
        assert_eq!(z, Zustellung::Zwischenablage);
        assert_eq!(ablage_lesen(Primary).unwrap_or_default(), "");
        assert_eq!(ablage_lesen(Clipboard).as_deref(), Some("drei"));
    }

    #[test]
    fn aufruf_nativ_ruft_das_werkzeug_direkt() {
        assert_eq!(aufruf("ydotool", false), vec!["ydotool".to_string()]);
    }

    #[test]
    fn aufruf_im_flatpak_nimmt_flatpak_spawn() {
        assert_eq!(
            aufruf("ydotool", true),
            vec![
                "flatpak-spawn".to_string(),
                "--host".to_string(),
                "ydotool".to_string()
            ]
        );
    }
}
