//! macOS: AppKit und CoreGraphics über objc2 — dasselbe, was die
//! Swift-Fassung (`PushToTalk.swift`, `WindowChrome.swift`) tat.

use std::os::raw::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType, TCFTypeRef};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};

use block2::RcBlock;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardTypeString,
    NSView, NSWindowButton, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSString};
use tonfeder_domain::einstellungen::{Einfuegen, Taste};
use tonfeder_domain::ptt::Ereignis;
use unicode_segmentation::UnicodeSegmentation;

use super::Zustellung;
use crate::protokoll;

// MARK: Freigabe

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef)
        -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

pub fn freigabe() -> bool {
    // SAFETY: reine Abfrage ohne Argumente.
    unsafe { AXIsProcessTrusted() }
}

pub fn freigabe_anfragen() -> Result<(), String> {
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    let schluessel = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let optionen = CFDictionary::from_CFType_pairs(&[(schluessel, CFBoolean::true_value())]);
    // SAFETY: gültiges Wörterbuch, lebt während des Aufrufs.
    let erlaubt = unsafe { AXIsProcessTrustedWithOptions(optionen.as_concrete_TypeRef()) };
    if !erlaubt {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
    Ok(())
}

/// Hat Tonfeder die Mikrofonfreigabe? `None`: noch nicht gefragt.
/// AVCaptureDevice `authorizationStatusForMediaType:` mit `AVMediaTypeAudio`
/// („soun“): 0 offen, 1 eingeschränkt, 2 verweigert, 3 erlaubt.
pub fn mikrofon_erlaubt() -> Option<bool> {
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {}
    let klasse = objc2::runtime::AnyClass::get(c"AVCaptureDevice")?;
    let art = NSString::from_str("soun");
    let status: isize = unsafe { objc2::msg_send![klasse, authorizationStatusForMediaType: &*art] };
    match status {
        3 => Some(true),
        1 | 2 => Some(false),
        _ => None,
    }
}

pub fn mikrofon_einstellungen() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        .spawn();
}

// MARK: Systemton (Core-Audio-Prozess-Taps)

/// Der Systemton kommt auf dem Mac aus einem Core-Audio-Prozess-Tap
/// (`AudioHardwareCreateProcessTap`, macOS 14.2+). Ältere Systeme melden das
/// hier ehrlich, ohne abzustürzen.
pub(crate) fn systemton_hinweis() -> Option<&'static str> {
    if macos_version() >= (14, 2) {
        None
    } else {
        Some("Der Systemton braucht macOS 14.2 oder neuer")
    }
}

// ---- Core-Audio-Roh-FFI (keine neue Abhängigkeit: CoreAudio ist ein System-Framework) ----

type OSStatus = i32;
type AudioObjectID = u32;
/// `AudioDeviceIOProc` / `AudioDeviceIOProcID` ist ein Funktionszeiger; hier
/// nur als Griff weitergereicht, nie aufgerufen.
type IoProc = unsafe extern "C" fn(
    AudioObjectID,
    *const AudioTimeStamp,
    *const AudioBufferList,
    *const AudioTimeStamp,
    *mut AudioBufferList,
    *const AudioTimeStamp,
    *mut c_void,
) -> OSStatus;

// Die Feldnamen spiegeln CoreAudio wider (C-Konvention), deshalb non_snake_case.
#[allow(non_snake_case)]
#[repr(C)]
struct AudioObjectPropertyAddress {
    mSelector: u32,
    mScope: u32,
    mElement: u32,
}

#[allow(non_snake_case)]
#[repr(C)]
struct AudioBuffer {
    mNumberChannels: u32,
    mDataByteSize: u32,
    mData: *mut c_void,
}

#[allow(non_snake_case)]
#[repr(C)]
struct AudioBufferList {
    mNumberBuffers: u32,
    mBuffers: [AudioBuffer; 1],
}

// Nur als Zeiger weitergereicht (der IOProc liest die Zeitstempel nicht);
// trotzdem dem C-Layout nachempfunden, damit nichts unter die Räder kommt.
#[allow(non_snake_case)]
#[repr(C)]
struct AudioTimeStamp {
    mSampleTime: f64,
    mHostTime: u64,
    mRateScalar: f64,
    mWordClockTime: u64,
    _smpte: [u8; 24],
    _flags: u32,
    _reserved: u32,
}

#[allow(non_snake_case)]
#[repr(C)]
struct AudioStreamBasicDescription {
    mSampleRate: f64,
    mFormatID: u32,
    mFormatFlags: u32,
    mBytesPerPacket: u32,
    mFramesPerPacket: u32,
    mBytesPerFrame: u32,
    mChannelsPerFrame: u32,
    mBitsPerChannel: u32,
    mReserved: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioHardwareCreateProcessTap(
        beschreibung: *mut c_void,
        tap: *mut AudioObjectID,
    ) -> OSStatus;
    fn AudioHardwareDestroyProcessTap(tap: AudioObjectID) -> OSStatus;
    fn AudioHardwareCreateAggregateDevice(
        beschreibung: *const c_void,
        aggregat: *mut AudioObjectID,
    ) -> OSStatus;
    fn AudioHardwareDestroyAggregateDevice(aggregat: AudioObjectID) -> OSStatus;
    fn AudioObjectGetPropertyDataSize(
        obj: AudioObjectID,
        adresse: *const AudioObjectPropertyAddress,
        qualifier_groesse: u32,
        qualifier: *const c_void,
        groesse: *mut u32,
    ) -> OSStatus;
    fn AudioObjectGetPropertyData(
        obj: AudioObjectID,
        adresse: *const AudioObjectPropertyAddress,
        qualifier_groesse: u32,
        qualifier: *const c_void,
        groesse: *mut u32,
        daten: *mut c_void,
    ) -> OSStatus;
    fn AudioDeviceCreateIOProcID(
        geraet: AudioObjectID,
        proc: IoProc,
        kontext: *mut c_void,
        out: *mut usize,
    ) -> OSStatus;
    fn AudioDeviceDestroyIOProcID(geraet: AudioObjectID, proc: usize) -> OSStatus;
    fn AudioDeviceStart(geraet: AudioObjectID, proc: usize) -> OSStatus;
    fn AudioDeviceStop(geraet: AudioObjectID, proc: usize) -> OSStatus;
}

const SYSTEM_OBJEKT: AudioObjectID = 1; // kAudioObjectSystemObject
const GLOBAL: u32 = u32::from_be_bytes(*b"glob"); // kAudioObjectPropertyScopeGlobal
const EINGANG: u32 = u32::from_be_bytes(*b"inpt"); // kAudioObjectPropertyScopeInput
const HAUPT: u32 = 0; // kAudioObjectPropertyElementMain
const DEFAULT_AUSGANG: u32 = u32::from_be_bytes(*b"dOut");
const PID_ZU_PROZESS: u32 = u32::from_be_bytes(*b"id2p");
const PROZESSE: u32 = u32::from_be_bytes(*b"prs#"); // kAudioHardwarePropertyProcessObjectList
const PROZESS_PID: u32 = u32::from_be_bytes(*b"ppid"); // kAudioProcessPropertyPID
const PROZESS_BUNDLE: u32 = u32::from_be_bytes(*b"pbid"); // kAudioProcessPropertyBundleID
const GERAET_UID: u32 = u32::from_be_bytes(*b"uid "); // kAudioDevicePropertyDeviceUID
const TAP_UID: u32 = u32::from_be_bytes(*b"tuid"); // kAudioTapPropertyUID
const STREAM_FORMAT: u32 = u32::from_be_bytes(*b"sfmt"); // kAudioDevicePropertyStreamFormat
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const FLOAT_FLAG: u32 = 1 << 0; // kAudioFormatFlagIsFloat

fn adresse(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: HAUPT,
    }
}

fn osstatus_text(status: OSStatus) -> String {
    String::from_utf8_lossy(&status.to_be_bytes()).into_owned()
}

/// Betriebssystemversion als (Haupt, Neben) — für die 14.2-Grenze des Taps.
fn macos_version() -> (u32, u32) {
    let name = b"kern.osproductversion\0";
    let mut groesse: usize = 0;
    // SAFETY: `name` ist eine gültige, nullterminierte Kennung.
    unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            std::ptr::null_mut(),
            &mut groesse,
            std::ptr::null_mut(),
            0,
        );
    }
    let mut puffer = vec![0u8; groesse.max(1)];
    // SAFETY: `puffer` fasst genau die gemeldeten Bytes.
    unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            puffer.as_mut_ptr() as *mut c_void,
            &mut groesse,
            std::ptr::null_mut(),
            0,
        );
    }
    let s = String::from_utf8_lossy(&puffer[..groesse.saturating_sub(1)]);
    let mut teile = s.split('.').filter_map(|t| t.parse::<u32>().ok());
    (teile.next().unwrap_or(0), teile.next().unwrap_or(0))
}

/// Das eigene Prozessobjekt der HAL (zum Ausschließen), `0` wenn wir gerade
/// kein HAL-Klient sind — dann schließt der Tap eben nichts aus.
fn prozess_objekt(pid: libc::pid_t) -> AudioObjectID {
    let mut pid = pid;
    let mut obj: AudioObjectID = 0;
    let mut groesse = std::mem::size_of::<AudioObjectID>() as u32;
    let a = adresse(PID_ZU_PROZESS, GLOBAL);
    // SAFETY: `pid` ist der Qualifier, `obj` nimmt die Antwort auf.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJEKT,
            &a,
            std::mem::size_of::<libc::pid_t>() as u32,
            &mut pid as *mut libc::pid_t as *const c_void,
            &mut groesse,
            &mut obj as *mut AudioObjectID as *mut c_void,
        )
    };
    if rc == 0 {
        obj
    } else {
        0
    }
}

/// Liest eine CFString-Eigenschaft eines Audio-Objekts (Aufrufer besitzt sie).
fn string_eigenschaft(obj: AudioObjectID, selector: u32, scope: u32) -> Option<String> {
    let mut wert: *const c_void = std::ptr::null();
    let mut groesse = std::mem::size_of::<*const c_void>() as u32;
    let a = adresse(selector, scope);
    // SAFETY: `wert` nimmt einen CFStringRef auf, `groesse` seine Länge.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            obj,
            &a,
            0,
            std::ptr::null(),
            &mut groesse,
            &mut wert as *mut *const c_void as *mut c_void,
        )
    };
    if rc != 0 || wert.is_null() {
        return None;
    }
    // SAFETY: Die HAL übergibt eine gehaltene Referenz (Create-Regel).
    let cf = unsafe { CFString::wrap_under_create_rule(CFStringRef::from_void_ptr(wert)) };
    Some(cf.to_string())
}

fn standard_ausgang_uid() -> Option<String> {
    let mut geraet: AudioObjectID = 0;
    let mut groesse = std::mem::size_of::<AudioObjectID>() as u32;
    let a = adresse(DEFAULT_AUSGANG, GLOBAL);
    // SAFETY: `geraet` nimmt die Geräte-ID auf.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJEKT,
            &a,
            0,
            std::ptr::null(),
            &mut groesse,
            &mut geraet as *mut AudioObjectID as *mut c_void,
        )
    };
    if rc != 0 || geraet == 0 {
        return None;
    }
    string_eigenschaft(geraet, GERAET_UID, GLOBAL)
}

/// Ein Ringpuffer mit einem Erzeuger (IOProc) und einem Verbraucher (Drainer).
/// Sperrfrei: der IOProc läuft unter harter Echtzeitfrist und darf nicht auf
/// eine Sperre warten. Bei Überlauf verwirft er das Älteste.
struct Ring {
    puffer: std::cell::UnsafeCell<Box<[f32]>>,
    maske: usize,
    lesen: AtomicUsize,
    schreiben: AtomicUsize,
    /// Zeitanker der ersten Probe: Nanosekunden seit `start`, 0 = noch keiner.
    anker_ns: AtomicU64,
    /// Gemeinsamer Nullpunkt, damit `anker_ns` wieder ein `Instant` ergibt.
    start: Instant,
    rate: u32,
    kanaele: usize,
}

// SAFETY: Zugriffe sind über die Atomare gegeneinander abgesichert; der Puffer
// wird nur indexweise von Erzeuger bzw. Verbraucher berührt (SPSC).
unsafe impl Sync for Ring {}

impl Ring {
    fn neu(kapazitaet: usize, rate: u32, kanaele: usize) -> Ring {
        let kap = kapazitaet.next_power_of_two();
        Ring {
            puffer: std::cell::UnsafeCell::new(vec![0.0f32; kap].into_boxed_slice()),
            maske: kap - 1,
            lesen: AtomicUsize::new(0),
            schreiben: AtomicUsize::new(0),
            anker_ns: AtomicU64::new(0),
            start: Instant::now(),
            rate,
            kanaele,
        }
    }

    /// IOProc: hängt Proben an, verwirft bei Überlauf das Älteste. Beim ersten
    /// Datenblock rechnet es den Zeitanker der Probe 0 aus.
    fn schieben(&self, v: &[f32]) {
        if self.anker_ns.load(Ordering::Relaxed) == 0 && !v.is_empty() {
            // Erster Callback mit Daten: Probe 0 liegt `n_roh` Geräte-Proben
            // zurück (Proben pro Kanal in Geräterate).
            let n_roh = v.len() / self.kanaele.max(1);
            let dauer = n_roh as f64 / self.rate.max(1) as f64;
            let t0 = Instant::now() - Duration::from_secs_f64(dauer);
            let ns = t0
                .checked_duration_since(self.start)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            self.anker_ns.store(ns, Ordering::Release);
        }
        // SAFETY: nur der Erzeuger schreibt; der Index liegt garantiert in dem
        // Schlitz, den der Verbraucher gerade nicht liest (siehe `holen`).
        let puffer = unsafe { &mut *self.puffer.get() };
        let kap = self.maske + 1;
        let mut s = self.schreiben.load(Ordering::Relaxed);
        for &x in v {
            let r = self.lesen.load(Ordering::Acquire);
            if s.wrapping_sub(r) >= kap {
                self.lesen.store(r.wrapping_add(1), Ordering::Release);
            }
            unsafe { *puffer.get_unchecked_mut(s & self.maske) = x };
            s = s.wrapping_add(1);
        }
        self.schreiben.store(s, Ordering::Release);
    }

    /// Zeitanker der ersten Probe, falls schon eine eingetroffen ist.
    fn anker(&self) -> Option<Instant> {
        let ns = self.anker_ns.load(Ordering::Acquire);
        (ns != 0).then(|| self.start + Duration::from_nanos(ns))
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    /// Drainer: holt alles Verfügbare; `true` heißt: es gab etwas.
    fn holen(&self, ziel: &mut Vec<f32>) -> bool {
        // SAFETY: nur der Verbraucher liest; Indizes sind mit den Atomaren
        // abgesichert (SPSC).
        let puffer = unsafe { &*self.puffer.get() };
        let mut r = self.lesen.load(Ordering::Relaxed);
        let s = self.schreiben.load(Ordering::Acquire);
        let n = s.wrapping_sub(r);
        ziel.reserve(n);
        for _ in 0..n {
            unsafe { ziel.push(*puffer.get_unchecked(r & self.maske)) };
            r = r.wrapping_add(1);
        }
        self.lesen.store(r, Ordering::Release);
        n > 0
    }

    fn leer(&self) -> bool {
        self.lesen.load(Ordering::Relaxed) == self.schreiben.load(Ordering::Acquire)
    }
}

/// Der laufende Prozess-Tap samt privatem Aggregate-Gerät und IOProc. `anhalten`
/// baut in der umgekehrten Reihenfolge ab.
pub(crate) struct ProzessTap {
    tap: AudioObjectID,
    aggregat: AudioObjectID,
    proc: usize,
    /// Hält den Ring am Leben, bis der IOProc abgebaut ist (sonst nur der Drainer).
    _ring: Arc<Ring>,
    stopp: Arc<AtomicBool>,
}

impl ProzessTap {
    /// Baut den Tap, das Aggregate-Gerät und den IOProc auf und startet die
    /// Übergabe an den Ringpuffer; kehrt sofort zurück. Bei jedem Fehler wird
    /// das bis dahin Aufgebaute wieder abgerissen.
    fn starten(
        geteilt: &Arc<Mutex<super::SystemtonPuffer>>,
        ziel: TapZiel<'_>,
    ) -> Result<ProzessTap, String> {
        let geraet_uid = match ziel {
            TapZiel::Geraet(uid) => Some(uid),
            TapZiel::Alles | TapZiel::Prozesse(_) => None,
        };
        if macos_version() < (14, 2) {
            return Err("Der Systemton braucht macOS 14.2 oder neuer".into());
        }

        // 1) Tap beschreiben: alle Prozesse, Mono-Mixdown — oder nur das
        //    gewählte Gerät — das eigene Prozessobjekt ausgeschlossen, privat
        //    und ungemutet.
        let beschreibung = tap_beschreibung(ziel)
            .ok_or_else(|| "Der Systemton-Tap ließ sich nicht anlegen".to_string())?;
        let mut tap: AudioObjectID = 0;
        // SAFETY: `beschreibung` lebt während des Aufrufs, `tap` nimmt die ID.
        let rc = unsafe {
            AudioHardwareCreateProcessTap(Retained::as_ptr(&beschreibung) as *mut c_void, &mut tap)
        };
        if rc != 0 || tap == 0 {
            return Err(format!(
                "Der Systemton-Tap ließ sich nicht erstellen ({})",
                osstatus_text(rc)
            ));
        }
        let tap_uid = string_eigenschaft(tap, TAP_UID, GLOBAL)
            .ok_or_else(|| "Der Systemton-Tap meldet keine Kennung".to_string())?;
        // Das gewählte Gerät gibt den Takt vor; sonst die Standardausgabe.
        let clock_uid = match geraet_uid {
            Some(uid) => uid.to_string(),
            None => standard_ausgang_uid()
                .ok_or_else(|| "Kein Ausgabegerät für den Systemton-Takt gefunden".to_string())?,
        };

        // 2) Privates Aggregate-Gerät mit dem Tap als Eingangsquelle.
        let sub = CFDictionary::from_CFType_pairs(&[(
            CFString::new("uid"),
            CFString::new(&clock_uid).into_CFType(),
        )]);
        let tapse = CFDictionary::from_CFType_pairs(&[
            (CFString::new("uid"), CFString::new(&tap_uid).into_CFType()),
            (CFString::new("drift"), CFNumber::from(1i32).into_CFType()),
        ]);
        let beschreibung_agg: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[
            (
                CFString::new("name"),
                CFString::new("Tonfeder Systemton").into_CFType(),
            ),
            (
                CFString::new("uid"),
                CFString::new(&format!(
                    "de.weppelmann.tonfeder.systemton-{}",
                    std::process::id()
                ))
                .into_CFType(),
            ),
            (
                CFString::new("private"),
                CFBoolean::true_value().into_CFType(),
            ),
            (
                CFString::new("tapautostart"),
                CFNumber::from(1i32).into_CFType(),
            ),
            (
                CFString::new("master"),
                CFString::new(&clock_uid).into_CFType(),
            ),
            (
                CFString::new("subdevices"),
                CFArray::from_CFTypes(&[sub.into_CFType()]).into_CFType(),
            ),
            (
                CFString::new("taps"),
                CFArray::from_CFTypes(&[tapse.into_CFType()]).into_CFType(),
            ),
        ]);
        let mut aggregat: AudioObjectID = 0;
        // SAFETY: `beschreibung_agg` lebt während des Aufrufs.
        let rc = unsafe {
            AudioHardwareCreateAggregateDevice(
                beschreibung_agg.as_concrete_TypeRef() as *const c_void,
                &mut aggregat,
            )
        };
        if rc != 0 || aggregat == 0 {
            // SAFETY: Tap sauber abreißen, damit nichts zurückbleibt.
            unsafe { AudioHardwareDestroyProcessTap(tap) };
            return Err(format!(
                "Das Systemton-Gerät ließ sich nicht erstellen ({})",
                osstatus_text(rc)
            ));
        }

        // 3) Format des Taps ablesen (Abtastrate, Kanäle) und den Umrechner setzen.
        let mut format = AudioStreamBasicDescription {
            mSampleRate: 0.0,
            mFormatID: 0,
            mFormatFlags: 0,
            mBytesPerPacket: 0,
            mFramesPerPacket: 0,
            mBytesPerFrame: 0,
            mChannelsPerFrame: 0,
            mBitsPerChannel: 0,
            mReserved: 0,
        };
        let mut groesse = std::mem::size_of::<AudioStreamBasicDescription>() as u32;
        let a = adresse(STREAM_FORMAT, EINGANG);
        // SAFETY: `format` nimmt die Beschreibung des Eingangsstroms auf.
        let rc = unsafe {
            AudioObjectGetPropertyData(
                aggregat,
                &a,
                0,
                std::ptr::null(),
                &mut groesse,
                &mut format as *mut AudioStreamBasicDescription as *mut c_void,
            )
        };
        if rc != 0 {
            unsafe { AudioHardwareDestroyAggregateDevice(aggregat) };
            unsafe { AudioHardwareDestroyProcessTap(tap) };
            return Err(format!(
                "Der Systemton meldet kein Format ({})",
                osstatus_text(rc)
            ));
        }
        if format.mFormatID != LINEAR_PCM || format.mFormatFlags & FLOAT_FLAG == 0 {
            unsafe { AudioHardwareDestroyAggregateDevice(aggregat) };
            unsafe { AudioHardwareDestroyProcessTap(tap) };
            return Err("Der Systemton liefert kein Gleitkomma-Format".into());
        }
        let rate = if format.mSampleRate > 0.0 {
            format.mSampleRate.round() as u32
        } else {
            48_000
        };
        let kanaele = format.mChannelsPerFrame.max(1) as usize;
        if let Ok(mut g) = geteilt.lock() {
            g.umrechner = Some(super::Umrechner::neu(rate, super::TARGET_RATE));
        }

        // 4) Ringpuffer + Drainer: der IOProc schiebt rohe Proben hinein, der
        //    Drainer rechnet um und hängt an den gemeinsamen Puffer an.
        let ring = Arc::new(Ring::neu(rate as usize * 2, rate, kanaele));
        let stopp = Arc::new(AtomicBool::new(false));
        {
            let geteilt = Arc::clone(geteilt);
            let ring = Arc::clone(&ring);
            let stopp = Arc::clone(&stopp);
            std::thread::Builder::new()
                .name("systemton-drain".into())
                .spawn(move || drainierer(geteilt, ring, stopp, kanaele))
                .map_err(|e| format!("Systemton-Drainer startet nicht: {e}"))?;
        }

        // 5) IOProc anmelden und starten (löst die Audio-Aufnahme-Erlaubnis aus).
        let kontext = Arc::as_ptr(&ring) as *mut c_void;
        let mut proc: usize = 0;
        // SAFETY: `kontext` zeigt auf den Ring, der den IOProc überlebt.
        let rc = unsafe { AudioDeviceCreateIOProcID(aggregat, io_proc, kontext, &mut proc) };
        if rc != 0 || proc == 0 {
            stopp.store(true, Ordering::Release);
            unsafe { AudioHardwareDestroyAggregateDevice(aggregat) };
            unsafe { AudioHardwareDestroyProcessTap(tap) };
            return Err(format!(
                "Der Systemton-IOProc ließ sich nicht anmelden ({})",
                osstatus_text(rc)
            ));
        }
        // SAFETY: `proc` ist der eben erzeugte IOProc auf `aggregat`.
        let rc = unsafe { AudioDeviceStart(aggregat, proc) };
        if rc != 0 {
            stopp.store(true, Ordering::Release);
            unsafe { AudioDeviceDestroyIOProcID(aggregat, proc) };
            unsafe { AudioHardwareDestroyAggregateDevice(aggregat) };
            unsafe { AudioHardwareDestroyProcessTap(tap) };
            return Err(format!(
                "Der Systemton ließ sich nicht starten ({})",
                osstatus_text(rc)
            ));
        }
        protokoll!("systemton: Tap mit {rate} Hz, {kanaele} Kanäle");
        Ok(ProzessTap {
            tap,
            aggregat,
            proc,
            _ring: ring,
            stopp,
        })
    }

    /// Stoppt den IOProc und reißt Aggregat und Tap in der richtigen
    /// Reihenfolge ab (nie auf dem IOProc-Thread).
    pub(crate) fn anhalten(&self) {
        self.stopp.store(true, Ordering::Release);
        // SAFETY: IDs stammen aus dieser Aufnahme und werden genau einmal beendet.
        unsafe {
            AudioDeviceStop(self.aggregat, self.proc);
            AudioDeviceDestroyIOProcID(self.aggregat, self.proc);
            AudioHardwareDestroyAggregateDevice(self.aggregat);
            AudioHardwareDestroyProcessTap(self.tap);
        }
    }
}

/// Der IOProc: schiebt die eingehenden Float32-Proben in den Ring — nur das,
/// nichts, was eine Sperre braucht oder allokiert.
extern "C" fn io_proc(
    _geraet: AudioObjectID,
    _jetzt: *const AudioTimeStamp,
    eingang: *const AudioBufferList,
    _eingang_zeit: *const AudioTimeStamp,
    _ausgang: *mut AudioBufferList,
    _ausgang_zeit: *const AudioTimeStamp,
    kontext: *mut c_void,
) -> OSStatus {
    if eingang.is_null() || kontext.is_null() {
        return 0;
    }
    // SAFETY: `kontext` zeigt auf den Ring (siehe `ProzessTap::starten`).
    let ring = unsafe { &*(kontext as *const Ring) };
    // SAFETY: `eingang` ist die vom HAL bereitgestellte Pufferliste.
    let liste = unsafe { &*eingang };
    if liste.mNumberBuffers == 0 {
        return 0;
    }
    let puffer = &liste.mBuffers[0];
    if puffer.mData.is_null() || puffer.mDataByteSize == 0 {
        return 0;
    }
    let anzahl = puffer.mDataByteSize as usize / std::mem::size_of::<f32>();
    // SAFETY: `mData` zeigt auf `anzahl` Float32 (interleaved, vom Tap geliefert).
    let proben = unsafe { std::slice::from_raw_parts(puffer.mData as *const f32, anzahl) };
    ring.schieben(proben);
    0
}

/// Zieht Proben aus dem Ring, rechnet auf 16 kHz um und hängt sie an den
/// gemeinsamen Puffer — bis zum Stopp, dann noch der Rest.
fn drainierer(
    geteilt: Arc<Mutex<super::SystemtonPuffer>>,
    ring: Arc<Ring>,
    stopp: Arc<AtomicBool>,
    kanaele: usize,
) {
    let mut stueck = Vec::with_capacity(4096);
    let mut verankert = false;
    loop {
        stueck.clear();
        let hatte = ring.holen(&mut stueck);
        if hatte {
            if !verankert {
                // Zeitanker der ersten Probe übernehmen (der IOProc rechnet ihn
                // aus, weil er die Sperre nicht anfassen darf).
                if let Some(anker) = ring.anker() {
                    if let Ok(mut g) = geteilt.lock() {
                        if g.start.is_none() {
                            g.start = Some(anker);
                        }
                    }
                    verankert = true;
                }
            }
            super::systemton_anhaengen(&stueck, &geteilt, kanaele, ring.rate());
        }
        if stopp.load(Ordering::Acquire) && ring.leer() {
            break;
        }
        if !hatte {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Wem der Tap zuhört.
#[derive(Clone, Copy)]
enum TapZiel<'a> {
    /// Allem, was der Rechner abspielt.
    Alles,
    /// Nur dem Ausgabegerät mit dieser UID.
    Geraet(&'a str),
    /// Nur diesen Prozessobjekten (ein Programm samt Helfern).
    Prozesse(&'a [AudioObjectID]),
}

/// Legt die `CATapDescription` an: globaler Mono-Mixdown, nur das gewählte
/// Gerät oder nur bestimmte Prozesse; sonst das eigene Prozessobjekt
/// ausgeschlossen. Privat und ungemutet (der Nutzer hört weiter).
fn tap_beschreibung(ziel: TapZiel<'_>) -> Option<Retained<AnyObject>> {
    // In einem Autorelease-Pool, damit NSNumber/NSArray/NSString (autoreleased)
    // nicht auf dem lang laufenden Thread zurückbleiben.
    objc2::rc::autoreleasepool(|_| {
        let klasse = objc2::runtime::AnyClass::get(c"CATapDescription")?;
        // SAFETY: `alloc` liefert ein Objekt mit +1.
        let obj: *mut AnyObject = unsafe { objc2::msg_send![klasse, alloc] };
        let liste: *mut AnyObject = {
            let array_klasse = objc2::runtime::AnyClass::get(c"NSArray")?;
            let prozess = prozess_objekt(unsafe { libc::getpid() });
            if prozess != 0 {
                let zahl_klasse = objc2::runtime::AnyClass::get(c"NSNumber")?;
                // SAFETY: `numberWithUnsignedInt:` liefert ein autoreleased NSNumber.
                let zahl: *mut AnyObject =
                    unsafe { objc2::msg_send![zahl_klasse, numberWithUnsignedInt: prozess] };
                // SAFETY: `arrayWithObject:` liefert ein autoreleased NSArray.
                unsafe { objc2::msg_send![array_klasse, arrayWithObject: zahl] }
            } else {
                // SAFETY: `array` liefert ein leeres autoreleased NSArray.
                unsafe { objc2::msg_send![array_klasse, array] }
            }
        };
        // SAFETY: `init…` übernimmt das +1 von `alloc`.
        let obj: *mut AnyObject = match ziel {
            TapZiel::Prozesse(prozesse) => {
                let array_klasse = objc2::runtime::AnyClass::get(c"NSMutableArray")?;
                let zahl_klasse = objc2::runtime::AnyClass::get(c"NSNumber")?;
                // SAFETY: `array` liefert ein leeres, autoreleased NSMutableArray.
                let auswahl: *mut AnyObject = unsafe { objc2::msg_send![array_klasse, array] };
                for &p in prozesse {
                    // SAFETY: autoreleased NSNumber, vom Array gehalten.
                    unsafe {
                        let zahl: *mut AnyObject =
                            objc2::msg_send![zahl_klasse, numberWithUnsignedInt: p];
                        let _: () = objc2::msg_send![auswahl, addObject: zahl];
                    }
                }
                // `initMonoMixdownOfProcesses:` (macOS 14.2+): nur diese Prozesse.
                unsafe { objc2::msg_send![obj, initMonoMixdownOfProcesses: auswahl] }
            }
            TapZiel::Geraet(uid) => {
                let uid = NSString::from_str(uid);
                // `initExcludingProcesses:andDeviceUID:withStream:` (macOS 14.2+):
                // Tap auf das benannte Gerät, Stream 0, eigene Prozesse ausgeschlossen.
                unsafe {
                    objc2::msg_send![
                        obj,
                        initExcludingProcesses: liste,
                        andDeviceUID: &*uid,
                        withStream: 0isize
                    ]
                }
            }
            TapZiel::Alles => {
                // Globaler Mono-Mixdown über alle Geräte (wie bisher).
                unsafe { objc2::msg_send![obj, initMonoGlobalTapButExcludeProcesses: liste] }
            }
        };
        // SAFETY: +1 von `init` wird übernommen.
        let beschreibung = unsafe { Retained::from_raw(obj) }?;
        // SAFETY: einfache Eigenschaften des eigenen Objekts.
        unsafe {
            let _: () = objc2::msg_send![&*beschreibung, setPrivate: true];
            let _: () = objc2::msg_send![&*beschreibung, setMuteBehavior: 0isize];
            // CATapUnmuted
        }
        Some(beschreibung)
    })
}

/// UID des Ausgabegeräts mit diesem Anzeigenamen; cpal liefert sie auf dem Mac
/// über `DeviceTrait::id` (`kAudioDevicePropertyDeviceUID`).
fn ausgabe_uid(name: &str) -> Option<String> {
    use cpal::traits::DeviceTrait;
    let d = super::ausgabegeraet_suchen(name)?;
    d.id().ok().map(|i| i.id().to_string())
}

pub(crate) fn systemton_oeffnen(
    geteilt: &Arc<Mutex<super::SystemtonPuffer>>,
    geraet: Option<&str>,
    ersatz_erlaubt: bool,
) -> Result<super::SystemtonStrom, String> {
    let uid = match geraet {
        Some(name) => super::ausgang_pruefen(name, ausgabe_uid(name), ersatz_erlaubt)?,
        None => None,
    };
    if let Some(name) = geraet {
        if uid.is_none() {
            crate::protokoll!("systemton: {name} fehlt, nehme Standardausgabe");
        }
    }
    let ziel = match uid.as_deref() {
        Some(uid) => TapZiel::Geraet(uid),
        None => TapZiel::Alles,
    };
    ProzessTap::starten(geteilt, ziel).map(super::SystemtonStrom::Mac)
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

// MARK: Einfügen

/// Apps, die ein künstliches ⌘V nicht annehmen: Terminals reichen das Einfügen
/// an die Shell weiter. Dort wird Zeichen für Zeichen getippt.
const TIPPEN_BEVORZUGT: &[&str] = &[
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "dev.warp.Warp",
    "io.alacritty",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "co.zeit.hyper",
    "com.github.wez.wezterm",
    "dev.herdr.app",
];

fn vordergrund_app() -> Option<String> {
    let ws = NSWorkspace::sharedWorkspace();
    let app = ws.frontmostApplication()?;
    app.bundleIdentifier().map(|s| s.to_string())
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
    if let (Some(_), true, Some(v)) = (ziel, zurueck, vorher.as_deref()) {
        if Some(v) != ziel {
            std::thread::sleep(Duration::from_millis(150));
            let _ = std::process::Command::new("/usr/bin/open")
                .args(["-b", v])
                .status();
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
            .is_some_and(|b| TIPPEN_BEVORZUGT.contains(&b) || b.starts_with("dev.herdr.")),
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
    if enter && ergebnis != Zustellung::Zwischenablage {
        std::thread::sleep(Duration::from_millis(if tippen { 60 } else { 180 }));
        taste_druecken(36, CGEventFlags::empty());
    }
    ergebnis
}

fn quelle() -> Option<CGEventSource> {
    // Private: eine Quelle ohne geerbten Modifikatorzustand. Getippte Zeichen
    // bleiben Zeichen, auch wenn die PTT-Taste noch als „unten“ registriert ist.
    CGEventSource::new(CGEventSourceStateID::Private).ok()
}

fn taste_druecken(code: u16, flags: CGEventFlags) {
    let Some(q) = quelle() else { return };
    for unten in [true, false] {
        if let Ok(e) = CGEvent::new_keyboard_event(q.clone(), code, unten) {
            e.set_flags(flags);
            e.post(CGEventTapLocation::HID);
            std::thread::sleep(Duration::from_millis(12));
        }
    }
}

/// Wartet, bis keine Modifikatortaste mehr gedrückt ist. Die PTT-Taste (oft
/// ein Modifikator wie die rechte ⌘) ist nach dem Loslassen noch einen Moment
/// als „unten“ registriert — getippte Zeichen würden sonst zu Kürzeln.
fn warte_auf_modifikatoren() {
    let anfang = Instant::now();
    // SAFETY: reine Abfrage des globalen Modifikatorzustands (0 = CombinedSessionState).
    while unsafe { CGEventSourceFlagsState(0) } & 0x00FF_0000 != 0
        && anfang.elapsed() < Duration::from_millis(300)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Zeichen als Unicode-Ereignisse, in kleinen Stücken: Terminals verlieren
/// sonst lange Folgen oder bringen sie durcheinander. Ein bis zwei
/// Graphem-Cluster je Ereignis — ein Cluster wird nie getrennt.
fn tippe(text: &str) {
    warte_auf_modifikatoren();
    let Some(q) = quelle() else { return };
    // Ein Zeichen (Graphem) je Tastendruck: Electron-Apps wie Teams übernehmen
    // aus einem Ereignis mit mehreren Zeichen oft nur das erste. Gepostet wird
    // auf Sitzungsebene, mit Pausen, damit die App jedes Zeichen verarbeitet.
    for zeichen in text.graphemes(true) {
        for unten in [true, false] {
            if let Ok(e) = CGEvent::new_keyboard_event(q.clone(), 0, unten) {
                // Leere Flags je Ereignis: geerbte Modifikatoren sind aus.
                e.set_flags(CGEventFlags::empty());
                e.set_string(zeichen);
                e.post(CGEventTapLocation::Session);
            }
            std::thread::sleep(Duration::from_millis(if unten { 4 } else { 9 }));
        }
    }
}

/// Über die Zwischenablage und ⌘V; der alte Inhalt kommt danach zurück —
/// aber nur, wenn der Nutzer inzwischen nichts Neues kopiert hat.
fn einfuegen(text: &str) -> Zustellung {
    // Wie beim Tippen: ein noch gedrückter Modifikator macht aus ⌘V ein anderes
    // Kürzel. Erst warten, bis alles losgelassen ist, dann einfügen.
    warte_auf_modifikatoren();
    let pb = NSPasteboard::generalPasteboard();
    // SAFETY: Konstante aus AppKit.
    let typ = unsafe { NSPasteboardTypeString };
    let alt = pb.stringForType(typ).map(|s| s.to_string());
    pb.clearContents();
    if !pb.setString_forType(&NSString::from_str(text), typ) {
        return Zustellung::Fehler("Die Zwischenablage ließ sich nicht beschreiben.".into());
    }
    let unsere = pb.changeCount();
    std::thread::sleep(Duration::from_millis(12));
    // Nur Command als Flag — ⌘V und sonst nichts.
    taste_druecken(9, CGEventFlags::CGEventFlagCommand);
    if let Some(alt) = alt {
        // Electron-Apps (Teams & Co.) lesen die Zwischenablage spät; erst nach
        // dieser Ruhe zurücklegen, sonst fügen sie den alten Inhalt ein.
        std::thread::sleep(Duration::from_millis(800));
        if pb.changeCount() == unsere {
            pb.clearContents();
            pb.setString_forType(&NSString::from_str(&alt), typ);
        }
    }
    Zustellung::Eingefuegt
}

// MARK: Globale Taste

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

/// Die Modifikator-Flagge einer Modifikatortaste (nach virtuellem Code).
fn flagge_fuer(code: u16) -> Option<NSEventModifierFlags> {
    Some(match code {
        54 | 55 => NSEventModifierFlags::Command,
        56 | 60 => NSEventModifierFlags::Shift,
        57 => NSEventModifierFlags::CapsLock,
        58 | 61 => NSEventModifierFlags::Option,
        59 | 62 => NSEventModifierFlags::Control,
        63 => NSEventModifierFlags::Function,
        _ => return None,
    })
}

fn alle_modifikatoren() -> NSEventModifierFlags {
    NSEventModifierFlags::Command
        | NSEventModifierFlags::Control
        | NSEventModifierFlags::Shift
        | NSEventModifierFlags::Option
        | NSEventModifierFlags::Function
}

fn maske() -> NSEventMask {
    NSEventMask::FlagsChanged
        | NSEventMask::KeyDown
        | NSEventMask::KeyUp
        | NSEventMask::OtherMouseDown
        | NSEventMask::OtherMouseUp
}

/// Installiert einen globalen und einen lokalen Beobachter für `behandeln`.
fn beobachten(
    behandeln: Arc<dyn Fn(&NSEvent) + Send + Sync>,
) -> Option<(Retained<AnyObject>, Retained<AnyObject>)> {
    MainThreadMarker::new()?;
    let b1 = behandeln.clone();
    let global = RcBlock::new(move |e: NonNull<NSEvent>| {
        // SAFETY: AppKit übergibt ein gültiges Ereignis für die Dauer des Aufrufs.
        b1(unsafe { e.as_ref() });
    });
    let b2 = behandeln;
    let lokal = RcBlock::new(move |e: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: wie oben; das Ereignis wird unverändert weitergereicht.
        b2(unsafe { e.as_ref() });
        e.as_ptr()
    });
    // Haupt-Thread geprüft; AppKit hält die Blöcke, solange die Beobachter leben.
    let g = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(maske(), &global)?;
    // SAFETY: der lokale Block gibt das unveränderte Ereignis zurück.
    let l = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(maske(), &lokal) }?;
    Some((g, l))
}

pub struct Tasten {
    taste: Taste,
    _global: Retained<AnyObject>,
    _lokal: Retained<AnyObject>,
    /// Fängt Maustasten und normale Tasten ab, bevor die App im Vordergrund
    /// sie sieht (sonst blättert Maustaste 4 in Teams/Browsern zurück und das
    /// Eingabefeld verliert den Fokus).
    _abfang: Option<Abfang>,
}

/// Ein aktiver Event-Tap im Haupt-Runloop, der die Auslösetaste schluckt.
struct Abfang {
    _tap: core_graphics::event::CGEventTap<'static>,
    _quelle: core_foundation::runloop::CFRunLoopSource,
}

impl Abfang {
    /// Nur für Maustasten und Tasten, die keine Modifikatoren sind — die
    /// tippen etwas bzw. lösen in der App etwas aus.
    fn starten(
        taste: Taste,
        start: Instant,
        unten: Arc<AtomicBool>,
        ziel: Sender<Ereignis>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        use core_foundation::base::TCFType;
        use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
        use core_graphics::event::{
            CGEventTap, CGEventTapOptions, CGEventTapPlacement, CGEventType, EventField,
        };
        use std::sync::atomic::AtomicUsize;

        if taste.ist_modifikator() {
            return None;
        }
        let ereignisse = match taste {
            Taste::Maus(_) => vec![
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGEventType::OtherMouseDragged,
            ],
            _ => vec![CGEventType::KeyDown, CGEventType::KeyUp],
        };
        // Der Port, um den Tap nach einer Zeitüberschreitung wieder einzuschalten.
        let port = Arc::new(AtomicUsize::new(0));
        let port_im_rueckruf = port.clone();
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            ereignisse,
            move |_proxy, typ, e| {
                if matches!(
                    typ,
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
                ) {
                    let p = port_im_rueckruf.load(Ordering::SeqCst);
                    if p != 0 {
                        // SAFETY: der Port gehört dem lebenden Tap.
                        unsafe { CGEventTapEnable(p as *mut std::ffi::c_void, true) };
                    }
                    return Some(e.clone());
                }
                let ms = start.elapsed().as_millis() as u64;
                let mods = e.get_flags().bits() & 0x00FF_0000;
                let (eigen, runter) = match (taste, typ) {
                    (
                        Taste::Maus(b),
                        CGEventType::OtherMouseDown
                        | CGEventType::OtherMouseUp
                        | CGEventType::OtherMouseDragged,
                    ) => {
                        let knopf =
                            e.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER) as u16;
                        (knopf == b, matches!(typ, CGEventType::OtherMouseDown))
                    }
                    (t, CGEventType::KeyDown | CGEventType::KeyUp) => {
                        let code =
                            e.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
                        (Some(code) == t.code(), matches!(typ, CGEventType::KeyDown))
                    }
                    _ => (false, false),
                };
                if !eigen {
                    return Some(e.clone());
                }
                let wiederholung = matches!(typ, CGEventType::KeyDown)
                    && e.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
                let ereignis = if matches!(typ, CGEventType::OtherMouseDragged) || wiederholung {
                    None
                } else if runter {
                    if unten.swap(true, Ordering::SeqCst) {
                        None
                    } else {
                        Some(Ereignis::Taste {
                            unten: true,
                            andere: mods != 0,
                            ms,
                        })
                    }
                } else {
                    unten.store(false, Ordering::SeqCst);
                    Some(Ereignis::Taste {
                        unten: false,
                        andere: false,
                        ms,
                    })
                };
                if let Some(x) = ereignis {
                    let _ = ziel.send(x);
                    wecken();
                }
                // Geschluckt: die App im Vordergrund sieht die Taste nie.
                None
            },
        )
        .ok()?;
        port.store(
            tap.mach_port.as_concrete_TypeRef() as usize,
            Ordering::SeqCst,
        );
        let quelle = tap.mach_port.create_runloop_source(0).ok()?;
        // SAFETY: Haupt-Runloop (wir laufen auf dem Haupt-Thread), gemeinsame Modi.
        unsafe { CFRunLoop::get_main().add_source(&quelle, kCFRunLoopCommonModes) };
        tap.enable();
        Some(Self {
            _tap: tap,
            _quelle: quelle,
        })
    }
}

impl Drop for Abfang {
    fn drop(&mut self) {
        use core_foundation::base::TCFType;
        // SAFETY: Port des eigenen Taps; danach nimmt der Runloop nichts mehr an.
        unsafe {
            CGEventTapEnable(
                self._tap.mach_port.as_concrete_TypeRef() as *mut std::ffi::c_void,
                false,
            )
        };
        // SAFETY: dieselbe Quelle, die `starten` dem Haupt-Runloop hinzugefügt hat.
        unsafe {
            core_foundation::runloop::CFRunLoop::get_main().remove_source(
                &self._quelle,
                core_foundation::runloop::kCFRunLoopCommonModes,
            )
        };
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapEnable(tap: *mut std::ffi::c_void, an: bool);
}

impl Tasten {
    /// Muss auf dem Haupt-Thread laufen (AppKit). Ohne Bedienungshilfen-Freigabe
    /// meldet der globale Beobachter einfach nichts — macOS sagt es nicht.
    pub fn starten(
        taste: Taste,
        ziel: Sender<Ereignis>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let start = Instant::now();
        let unten = Arc::new(AtomicBool::new(false));
        let abfang = Abfang::starten(taste, start, unten.clone(), ziel.clone(), wecken.clone());
        let abgefangen = abfang.is_some();
        let behandeln = move |e: &NSEvent| {
            let ms = start.elapsed().as_millis() as u64;
            let typ = e.r#type();
            let gehalten = unten.load(Ordering::SeqCst);
            let mods = e.modifierFlags().intersection(alle_modifikatoren());
            let ereignis = match taste {
                // Der Tap meldet die Taste selbst; hier nur fremde Tasten beim Halten.
                _ if abgefangen
                    && typ != NSEventType::KeyDown
                    && typ != NSEventType::FlagsChanged =>
                {
                    None
                }
                t if abgefangen && typ == NSEventType::KeyDown && Some(e.keyCode()) == t.code() => {
                    None
                }
                _ if abgefangen && typ == NSEventType::KeyDown => {
                    gehalten.then(|| Ereignis::Tastendruck {
                        escape: e.keyCode() == 53,
                    })
                }
                _ if abgefangen => None,
                Taste::Maus(knopf)
                    if typ == NSEventType::OtherMouseDown || typ == NSEventType::OtherMouseUp =>
                {
                    if e.buttonNumber() as u16 != knopf {
                        None
                    } else {
                        let runter = typ == NSEventType::OtherMouseDown;
                        unten.store(runter, Ordering::SeqCst);
                        Some(Ereignis::Taste {
                            unten: runter,
                            andere: runter && !mods.is_empty(),
                            ms,
                        })
                    }
                }
                t if t.ist_modifikator() && typ == NSEventType::FlagsChanged => {
                    let code = t.code().unwrap_or(0);
                    let eigene = flagge_fuer(code).unwrap_or(NSEventModifierFlags::empty());
                    let andere = !(mods - eigene).is_empty();
                    if e.keyCode() == code {
                        let runter = e.modifierFlags().contains(eigene);
                        unten.store(runter, Ordering::SeqCst);
                        Some(Ereignis::Taste {
                            unten: runter,
                            andere,
                            ms,
                        })
                    } else if gehalten && andere {
                        Some(Ereignis::Modifikator)
                    } else {
                        None
                    }
                }
                t if !t.ist_modifikator()
                    && (typ == NSEventType::KeyDown || typ == NSEventType::KeyUp) =>
                {
                    let code = t.code();
                    let eigene = code.is_some() && Some(e.keyCode()) == code;
                    if eigene && typ == NSEventType::KeyDown {
                        // Die automatische Wiederholung ist kein neues Drücken.
                        if e.isARepeat() {
                            None
                        } else {
                            unten.store(true, Ordering::SeqCst);
                            Some(Ereignis::Taste {
                                unten: true,
                                andere: !mods.is_empty(),
                                ms,
                            })
                        }
                    } else if eigene {
                        unten.store(false, Ordering::SeqCst);
                        Some(Ereignis::Taste {
                            unten: false,
                            andere: false,
                            ms,
                        })
                    } else if typ == NSEventType::KeyDown && gehalten {
                        Some(Ereignis::Tastendruck {
                            escape: e.keyCode() == 53,
                        })
                    } else {
                        None
                    }
                }
                _ if typ == NSEventType::KeyDown && gehalten => Some(Ereignis::Tastendruck {
                    escape: e.keyCode() == 53,
                }),
                _ => None,
            };
            if let Some(x) = ereignis {
                let _ = ziel.send(x);
                wecken();
            }
        };
        let (g, l) = beobachten(Arc::new(behandeln))?;
        protokoll!(
            "ptt: Beobachter für {:?} aktiv (Freigabe: {}, abgefangen: {abgefangen})",
            taste,
            freigabe()
        );
        Some(Self {
            taste,
            _global: g,
            _lokal: l,
            _abfang: abfang,
        })
    }

    /// Laut Fenstersystem — bei Modifikatoren die allgemeine Flagge, nicht das
    /// Links/Rechts-Bit: Fremdtastaturen setzen das nicht immer, und ein falsches
    /// „oben“ würde jede Aufnahme nach einer Sekunde beenden.
    pub fn unten(&self) -> Option<bool> {
        // SAFETY: reine Abfragen; 0 = kCGEventSourceStateCombinedSessionState.
        unsafe {
            Some(match self.taste {
                Taste::Maus(b) => CGEventSourceButtonState(0, b as u32),
                t if t.ist_modifikator() => {
                    let flags = CGEventSourceFlagsState(0);
                    let maske: u64 = match t.code().unwrap_or(0) {
                        54 | 55 => 0x0010_0000,
                        56 | 60 => 0x0002_0000,
                        57 => 0x0001_0000,
                        58 | 61 => 0x0008_0000,
                        59 | 62 => 0x0004_0000,
                        _ => 0x0080_0000,
                    };
                    flags & maske != 0
                }
                t => CGEventSourceKeyState(0, t.code().unwrap_or(0)),
            })
        }
    }
}

impl Drop for Tasten {
    fn drop(&mut self) {
        // SAFETY: die Beobachter stammen aus `addGlobal/LocalMonitor…`.
        unsafe {
            NSEvent::removeMonitor(&self._global);
            NSEvent::removeMonitor(&self._lokal);
        }
    }
}

/// Wartet auf die nächste Taste oder Maustaste (ab der mittleren) und meldet
/// sie; Esc meldet `None`. Solange der Rückgabewert lebt, wird gelauscht.
pub struct Lauscher {
    _global: Retained<AnyObject>,
    _lokal: Retained<AnyObject>,
}

impl Lauscher {
    pub fn starten(
        ziel: Sender<Option<Taste>>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let fertig = Arc::new(AtomicBool::new(false));
        let behandeln = move |e: &NSEvent| {
            if fertig.load(Ordering::SeqCst) {
                return;
            }
            let typ = e.r#type();
            let gefunden = if typ == NSEventType::KeyDown && !e.isARepeat() {
                Some(if e.keyCode() == 53 {
                    None
                } else {
                    Some(Taste::aus_code(e.keyCode()))
                })
            } else if typ == NSEventType::FlagsChanged {
                // Nur das Drücken eines Modifikators zählt, nicht das Loslassen.
                let code = e.keyCode();
                flagge_fuer(code)
                    .filter(|f| e.modifierFlags().contains(*f))
                    .map(|_| Some(Taste::aus_code(code)))
            } else if typ == NSEventType::OtherMouseDown && e.buttonNumber() >= 2 {
                Some(Some(Taste::Maus(e.buttonNumber() as u16)))
            } else {
                None
            };
            if let Some(t) = gefunden {
                fertig.store(true, Ordering::SeqCst);
                let _ = ziel.send(t);
                wecken();
            }
        };
        let (g, l) = beobachten(Arc::new(behandeln))?;
        Some(Self {
            _global: g,
            _lokal: l,
        })
    }
}

impl Drop for Lauscher {
    fn drop(&mut self) {
        // SAFETY: wie bei `Tasten`.
        unsafe {
            NSEvent::removeMonitor(&self._global);
            NSEvent::removeMonitor(&self._lokal);
        }
    }
}

// MARK: Fenster

/// Setzt Schließen/Minimieren/Zoomen auf die Mittellinie des Kopfes; AppKit
/// legt sie nach Größenänderungen neu, deshalb jedes Bild aufrufen (billig:
/// nur wenn die Lage abweicht).
pub fn fensterknoepfe(fenster: &dyn raw_window_handle::HasWindowHandle, kopf: f64, einzug: f64) {
    let Ok(griff) = fenster.window_handle() else {
        return;
    };
    let raw_window_handle::RawWindowHandle::AppKit(h) = griff.as_raw() else {
        return;
    };
    // SAFETY: eframe gibt eine gültige NSView des eigenen Fensters.
    let ansicht: &NSView = unsafe { h.ns_view.cast().as_ref() };
    let Some(w) = ansicht.window() else { return };
    if w.styleMask()
        .contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
    {
        return;
    }
    let knoepfe: Vec<_> = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .into_iter()
    .filter_map(|k| w.standardWindowButton(k))
    .collect();
    if knoepfe.len() != 3 {
        return;
    }
    let Some(leiste) = (unsafe { knoepfe[0].superview() }) else {
        return;
    };
    let groesse = knoepfe[0].frame().size.height;
    // Oberkante der Leiste in Fensterkoordinaten, Abstand zur Fensteroberkante.
    let lb = leiste.bounds();
    let oben_in_fenster = leiste
        .convertPoint_toView(NSPoint::new(0.0, lb.origin.y + lb.size.height), None)
        .y;
    let fenster_oben = w
        .contentView()
        .map(|v| v.frame().size.height)
        .unwrap_or(0.0);
    let versatz = fenster_oben - oben_in_fenster;
    let mitte_von_oben = kopf / 2.0 - versatz;
    let y = if leiste.isFlipped() {
        mitte_von_oben - groesse / 2.0
    } else {
        lb.size.height - mitte_von_oben - groesse / 2.0
    }
    .round();
    for (i, k) in knoepfe.iter().enumerate() {
        let ziel = NSPoint::new(einzug + i as f64 * 23.0, y);
        let ist = k.frame().origin;
        if (ist.x - ziel.x).abs() > 0.5 || (ist.y - ziel.y).abs() > 0.5 {
            k.setFrameOrigin(ziel);
        }
    }
}

// MARK: Anzeige beim Diktieren

use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSLineBreakMode, NSPanel, NSScreen,
    NSTextField, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSSize};

use super::AnzeigeFarben;

fn farbe(c: [f32; 4]) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64)
}

/// Ein nicht aktivierendes Panel wie in der Swift-Fassung: es erscheint über
/// allem, nimmt aber nie den Fokus — die Ziel-App behält die Tastatur.
pub struct Anzeige {
    panel: Retained<NSPanel>,
    flaeche: Retained<NSBox>,
    schein: Retained<NSBox>,
    punkt: Retained<NSBox>,
    titel: Retained<NSTextField>,
    text: Retained<NSTextField>,
    sichtbar: bool,
}

const BREITE: f64 = 400.0;
const HOEHE: f64 = 104.0;

impl Anzeige {
    pub fn neu() -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let rahmen = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(BREITE, HOEHE));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            rahmen,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: einfache Eigenschaften des eigenen Panels.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setLevel(25); // NSStatusWindowLevel
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        let inhalt = panel.contentView()?;
        let box_neu = |r: NSRect| {
            let b = NSBox::initWithFrame(mtm.alloc(), r);
            b.setBoxType(NSBoxType::Custom);
            b.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
            b
        };
        let flaeche = box_neu(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(BREITE, HOEHE),
        ));
        flaeche.setCornerRadius(18.0);
        flaeche.setBorderWidth(1.0);
        inhalt.addSubview(&flaeche);
        let mitte = NSPoint::new(16.0 + 13.0, HOEHE - 14.0 - 13.0);
        let schein = box_neu(NSRect::new(
            NSPoint::new(mitte.x - 13.0, mitte.y - 13.0),
            NSSize::new(26.0, 26.0),
        ));
        schein.setCornerRadius(13.0);
        schein.setBorderWidth(0.0);
        inhalt.addSubview(&schein);
        let punkt = box_neu(NSRect::new(
            NSPoint::new(mitte.x - 5.0, mitte.y - 5.0),
            NSSize::new(10.0, 10.0),
        ));
        punkt.setCornerRadius(5.0);
        punkt.setBorderWidth(0.0);
        inhalt.addSubview(&punkt);
        let x = 16.0 + 26.0 + 12.0;
        let titel = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        titel.setFont(Some(&NSFont::boldSystemFontOfSize(11.0)));
        titel.setFrame(NSRect::new(
            NSPoint::new(x, HOEHE - 16.0 - 16.0),
            NSSize::new(BREITE - x - 16.0, 16.0),
        ));
        titel.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        inhalt.addSubview(&titel);
        let text = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        text.setFont(Some(&NSFont::systemFontOfSize(14.0)));
        text.setFrame(NSRect::new(
            NSPoint::new(x, 14.0),
            NSSize::new(BREITE - x - 16.0, 42.0),
        ));
        text.setMaximumNumberOfLines(2);
        text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        inhalt.addSubview(&text);
        Some(Self {
            panel,
            flaeche,
            schein,
            punkt,
            titel,
            text,
            sichtbar: false,
        })
    }

    /// Zeigt oder aktualisiert die Anzeige. `puls` 0…1 lässt den Schein atmen.
    pub fn zeigen(
        &mut self,
        titel: &str,
        text: &str,
        leer: bool,
        erkennt: bool,
        puls: f32,
        f: &AnzeigeFarben,
    ) {
        self.flaeche.setFillColor(&farbe(f.flaeche));
        self.flaeche.setBorderColor(&farbe(f.rand));
        let p = if erkennt { f.warnung } else { f.akzent };
        self.punkt.setFillColor(&farbe(p));
        let mut s = f.akzent;
        s[3] *= 0.18 * (1.0 - 0.5 * puls);
        self.schein.setFillColor(&farbe(s));
        self.titel.setStringValue(&NSString::from_str(titel));
        self.titel.setTextColor(Some(&farbe(f.titel)));
        self.text.setStringValue(&NSString::from_str(text));
        self.text
            .setTextColor(Some(&farbe(if leer { f.leer } else { f.text })));
        if !self.sichtbar {
            self.sichtbar = true;
            // Unten mittig auf dem Bildschirm mit dem Mauszeiger.
            if let Some(mtm) = MainThreadMarker::new() {
                let zeiger = NSEvent::mouseLocation();
                let schirme = NSScreen::screens(mtm);
                let schirm = schirme
                    .iter()
                    .find(|s| {
                        let r = s.frame();
                        zeiger.x >= r.origin.x
                            && zeiger.x < r.origin.x + r.size.width
                            && zeiger.y >= r.origin.y
                            && zeiger.y < r.origin.y + r.size.height
                    })
                    .or_else(|| NSScreen::mainScreen(mtm));
                if let Some(s) = schirm {
                    let r = s.visibleFrame();
                    self.panel.setFrameOrigin(NSPoint::new(
                        r.origin.x + (r.size.width - BREITE) / 2.0,
                        r.origin.y + 96.0,
                    ));
                }
            }
            self.panel.orderFrontRegardless();
        }
    }

    pub fn verbergen(&mut self) {
        if self.sichtbar {
            self.sichtbar = false;
            self.panel.orderOut(None);
        }
    }
}

// MARK: Ziel-App, Ton, Anmelden

pub fn laufende_apps() -> Vec<(String, String)> {
    let ws = NSWorkspace::sharedWorkspace();
    let mut aus: Vec<(String, String)> = ws
        .runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Regular)
        .filter_map(|a| {
            let id = a.bundleIdentifier()?.to_string();
            if id == "de.weppelmann.phonondiktat" {
                return None;
            }
            Some((
                a.localizedName()
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| id.clone()),
                id,
            ))
        })
        .collect();
    aus.sort_by_key(|(n, _)| n.to_lowercase());
    aus.dedup_by(|a, b| a.1 == b.1);
    aus
}

/// Holt eine App nach vorn und wartet, bis sie es wirklich ist. Aus dem
/// Hintergrund ignoriert macOS `activate`; `open -b` geht, weil die Bitte dann
/// von LaunchServices kommt (gemessen in der Swift-Fassung).
fn nach_vorn(id: &str) -> bool {
    if vordergrund_app().as_deref() == Some(id) {
        return true;
    }
    let _ = std::process::Command::new("/usr/bin/open")
        .args(["-b", id])
        .status();
    let ende = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < ende {
        std::thread::sleep(Duration::from_millis(40));
        if vordergrund_app().as_deref() == Some(id) {
            // Kurz warten, bis das Fenster den Tastaturfokus hat.
            std::thread::sleep(Duration::from_millis(120));
            return true;
        }
    }
    false
}

pub fn beim_anmelden() -> bool {
    use objc2_service_management::{SMAppService, SMAppServiceStatus};
    // SAFETY: einfache Abfrage des eigenen Anmeldeobjekts.
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn beim_anmelden_setzen(an: bool) -> Result<(), String> {
    use objc2_service_management::SMAppService;
    // SAFETY: Registrieren/Abmelden des eigenen Bündels.
    let dienst = unsafe { SMAppService::mainAppService() };
    let ergebnis = unsafe {
        if an {
            dienst.registerAndReturnError()
        } else {
            dienst.unregisterAndReturnError()
        }
    };
    ergebnis.map_err(|f| f.localizedDescription().to_string())
}

/// macOS: Autostart läuft über `SMAppService::mainAppService()` und hängt an der
/// Bündel-ID `de.weppelmann.phonondiktat`, die mit der Umbenennung gleich bleibt.
/// Deshalb gibt es nichts zu übernehmen.
pub fn autostart_uebernehmen() {}

/// Im Dock zeigen (normale App) oder nur in der Menüleiste (Zubehör-App).
pub fn im_dock(zeigen: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let politik = if zeigen {
        objc2_app_kit::NSApplicationActivationPolicy::Regular
    } else {
        objc2_app_kit::NSApplicationActivationPolicy::Accessory
    };
    app.setActivationPolicy(politik);
    if zeigen {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

// MARK: Programme (Mithören)

/// Ein HAL-Klient: Prozessobjekt, PID und Bundle-ID.
struct AudioProzess {
    objekt: AudioObjectID,
    pid: libc::pid_t,
    bundle: String,
}

/// Alle Prozesse, die Core Audio benutzen (macOS 14.2+), ohne Tonfeder selbst.
fn audio_prozesse() -> Vec<AudioProzess> {
    if macos_version() < (14, 2) {
        return Vec::new();
    }
    let a = adresse(PROZESSE, GLOBAL);
    let mut groesse: u32 = 0;
    // SAFETY: fragt nur die Größe der Liste ab.
    let rc = unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJEKT, &a, 0, std::ptr::null(), &mut groesse)
    };
    if rc != 0 || groesse == 0 {
        return Vec::new();
    }
    let n = groesse as usize / std::mem::size_of::<AudioObjectID>();
    let mut objekte: Vec<AudioObjectID> = vec![0; n];
    // SAFETY: `objekte` fasst genau `groesse` Bytes.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJEKT,
            &a,
            0,
            std::ptr::null(),
            &mut groesse,
            objekte.as_mut_ptr() as *mut c_void,
        )
    };
    if rc != 0 {
        return Vec::new();
    }
    objekte.truncate(groesse as usize / std::mem::size_of::<AudioObjectID>());
    // SAFETY: einfache Abfrage der eigenen PID.
    let eigene = unsafe { libc::getpid() };
    objekte
        .into_iter()
        .filter_map(|objekt| {
            let mut pid: libc::pid_t = 0;
            let mut g = std::mem::size_of::<libc::pid_t>() as u32;
            let a = adresse(PROZESS_PID, GLOBAL);
            // SAFETY: `pid` nimmt die Antwort auf.
            let rc = unsafe {
                AudioObjectGetPropertyData(
                    objekt,
                    &a,
                    0,
                    std::ptr::null(),
                    &mut g,
                    &mut pid as *mut libc::pid_t as *mut c_void,
                )
            };
            if rc != 0 || pid == eigene {
                return None;
            }
            let bundle = string_eigenschaft(objekt, PROZESS_BUNDLE, GLOBAL)?;
            (!bundle.is_empty()).then_some(AudioProzess {
                objekt,
                pid,
                bundle,
            })
        })
        .collect()
}

/// Anzeigename eines Prozesses (ohne „Helper …“).
fn prozess_name(pid: libc::pid_t, bundle: &str) -> String {
    let name = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|a| a.localizedName())
        .map(|n| n.to_string());
    match name {
        Some(n) if !n.trim().is_empty() => super::programm_name(&n).to_string(),
        _ => super::programm_kennung(bundle)
            .rsplit('.')
            .next()
            .unwrap_or(bundle)
            .to_string(),
    }
}

/// Programme, die Core Audio benutzen, je Programm einmal (Helfer zählen zum
/// Programm).
pub(crate) fn programme() -> Vec<tonfeder_domain::mithoeren::Programm> {
    let mut aus: Vec<tonfeder_domain::mithoeren::Programm> = Vec::new();
    for p in audio_prozesse() {
        let kennung = super::programm_kennung(&p.bundle).to_string();
        if aus.iter().any(|x| x.kennung == kennung) {
            continue;
        }
        let name = prozess_name(p.pid, &p.bundle);
        aus.push(tonfeder_domain::mithoeren::Programm { kennung, name });
    }
    aus
}

/// Hört nur dem Programm `kennung` zu (samt seinen Helfer-Prozessen).
pub(crate) fn programm_oeffnen(
    geteilt: &Arc<Mutex<super::SystemtonPuffer>>,
    kennung: &str,
) -> Result<super::SystemtonStrom, String> {
    if let Some(h) = systemton_hinweis() {
        return Err(h.to_string());
    }
    let objekte: Vec<AudioObjectID> = audio_prozesse()
        .into_iter()
        .filter(|p| super::programm_kennung(&p.bundle) == kennung)
        .map(|p| p.objekt)
        .collect();
    if objekte.is_empty() {
        return Err(format!(
            "Das Programm spielt gerade nichts ab ({kennung}). Starte die Wiedergabe und versuch es noch einmal."
        ));
    }
    crate::protokoll!("programm: {kennung}, {} Prozesse", objekte.len());
    ProzessTap::starten(geteilt, TapZiel::Prozesse(&objekte)).map(super::SystemtonStrom::Mac)
}
