//! Was je nach Betriebssystem anders geht. Die Oberfläche ruft nur diese
//! Funktionen auf; `cfg` steht hier und nirgends sonst.

use tonfeder_domain::einstellungen::{Einfuegen, Taste};
use tonfeder_domain::klang::{self, Hinweis};
use tonfeder_domain::ptt::Ereignis;

#[cfg(target_os = "linux")]
use cpal::traits::StreamTrait;
use cpal::{FromSample, Sample, SizedSample};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::aufnahme::{Umrechner, TARGET_RATE};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as plattform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as plattform;
#[cfg(target_os = "linux")]
mod linux_programme;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as plattform;
#[cfg(target_os = "windows")]
mod windows_anzeige;

mod leiste;
mod mischer;
mod paket;
mod zeitachse;
pub use leiste::{Leiste, LeistenBefehl};
#[cfg(target_os = "linux")]
pub(crate) use mischer::Mischer;
pub use paket::{
    ausfuehrbar_machen, buendel_aus_dmg, msi_und_neustart, ohne_fenster, zip_entpacken,
};

/// Der cpal-Host für das Mikrofon (Diktat **und** Gesprächs-Mikrofonspur).
///
/// Linux: PipeWire, wenn es läuft (Fedora, Ubuntu ab 22.10, …). Dort heißen
/// die Geräte wie in den Systemeinstellungen, werden geteilt statt exklusiv
/// geöffnet, und „Standard“ folgt dem Standardeingang des Desktops. Über ALSA
/// gab es dieselbe Karte mehrfach unter gleichem Namen (`hw:`, `plughw:`,
/// `front:` …); gewählt wurde dann oft das rohe `hw:`-Gerät, das PipeWire
/// schon belegt. ALSA bleibt der Rückfall ohne PipeWire. Sonst der Standard-
/// Host (CoreAudio, WASAPI).
pub fn mikrofon_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    {
        if let Ok(host) = cpal::host_from_id(cpal::HostId::PipeWire) {
            return host;
        }
        match cpal::host_from_id(cpal::HostId::Alsa) {
            Ok(host) => host,
            Err(_) => cpal::default_host(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        cpal::default_host()
    }
}

/// Taugt das Gerät als Mikrofon in der Auswahl? Nur unter Linux wird gefiltert:
/// PipeWire listet auch Ausgänge (als „Duplex“, zum Mitschneiden) und eigene
/// Platzhalter; ALSA listet jede Karte über viele Zugänge.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn als_mikrofon(host: cpal::HostId, b: &cpal::DeviceDescription) -> bool {
    #[cfg(target_os = "linux")]
    {
        match host {
            cpal::HostId::PipeWire => {
                b.direction() == cpal::DeviceDirection::Input
                    && !b.name().starts_with("default_")
                    && b.driver() != Some("client-node")
            }
            cpal::HostId::Alsa => {
                let id = b.driver().unwrap_or("");
                id == "default"
                    || id == "pipewire"
                    || id == "pulse"
                    || id.starts_with("sysdefault:")
            }
            // Weitere Hosts (JACK, falls je eingeschaltet): nicht filtern.
            #[allow(unreachable_patterns)]
            _ => true,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Taugt das Gerät als Ausgabe für den Echo-Filter? Nur unter Linux wird
/// gefiltert: PipeWire meldet Sinks als „Duplex“ (zugleich aufnehmbar, der
/// Monitor), dazu Platzhalter und die Ausgänge einzelner Apps (client-node).
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn als_ausgabe(host: cpal::HostId, b: &cpal::DeviceDescription) -> bool {
    #[cfg(target_os = "linux")]
    {
        match host {
            cpal::HostId::PipeWire => {
                matches!(
                    b.direction(),
                    cpal::DeviceDirection::Output | cpal::DeviceDirection::Duplex
                ) && !b.name().starts_with("default_")
                    && b.driver() != Some("client-node")
            }
            // Ohne PipeWire (ALSA) gibt es keine sinnvolle Auswahl: der
            // Echo-Filter läuft dort nur auf der Standardausgabe (`default_sink`).
            cpal::HostId::Alsa => false,
            // Weitere Hosts (JACK, falls je eingeschaltet): nicht filtern.
            #[allow(unreachable_patterns)]
            _ => true,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Die wählbaren Ausgabegeraete (Anzeigenamen), eindeutig und sortiert — für
/// den Echo-Filter: nur was über dieses Gerät läuft, wird aus dem Mikrofon
/// herausgerechnet. `None` („Standardausgabe“) steht in der Oberfläche davor.
pub fn ausgabegeraete() -> Vec<String> {
    ausgabegeraete_mit_geraet()
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

/// Ausgabegeraete mit Handle, wie [`mikrofone`] für Eingaben.
fn ausgabegeraete_mit_geraet() -> Vec<(String, cpal::Device)> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = mikrofon_host();
    let id = host.id();
    let Ok(alle) = host.output_devices() else {
        return Vec::new();
    };
    let mut liste: Vec<(String, cpal::Device)> = alle
        .filter_map(|d| {
            let b = d.description().ok()?;
            als_ausgabe(id, &b).then(|| (b.name().trim().to_string(), d))
        })
        .filter(|(n, _)| !n.is_empty())
        .collect();
    liste.sort_by(|a, b| a.0.cmp(&b.0));
    let namen = eindeutig(liste.iter().map(|(n, _)| n.clone()).collect());
    liste
        .into_iter()
        .zip(namen)
        .map(|((_, d), n)| (n, d))
        .collect()
}

/// Das Ausgabegeraet mit diesem Anzeigenamen, frisch beim Host gesucht (nach
/// einem Gerätewechsel sind alte Handles ungültig).
pub fn ausgabegeraet_suchen(name: &str) -> Option<cpal::Device> {
    ausgabegeraete_mit_geraet()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, d)| d)
}

/// Die wählbaren Mikrofone mit eindeutigem Anzeigenamen, nach Namen sortiert.
/// Tragen zwei Geräte denselben Namen (zwei gleiche USB-Mikrofone), bekommt
/// das zweite eine Nummer — sonst wäre es nie wählbar.
pub fn mikrofone() -> Vec<(String, cpal::Device)> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = mikrofon_host();
    let id = host.id();
    let Ok(alle) = host.input_devices() else {
        return Vec::new();
    };
    let mut liste: Vec<(String, cpal::Device)> = alle
        .filter_map(|d| {
            let b = d.description().ok()?;
            als_mikrofon(id, &b).then(|| (b.name().trim().to_string(), d))
        })
        .filter(|(n, _)| !n.is_empty())
        .collect();
    liste.sort_by(|a, b| a.0.cmp(&b.0));
    let namen = eindeutig(liste.iter().map(|(n, _)| n.clone()).collect());
    liste
        .into_iter()
        .zip(namen)
        .map(|((_, d), n)| (n, d))
        .collect()
}

/// Gleiche Namen bekommen ab dem zweiten eine Nummer: „X“, „X (2)“, „X (3)“.
fn eindeutig(namen: Vec<String>) -> Vec<String> {
    let mut gesehen: Vec<String> = Vec::new();
    for name in namen {
        let mut neu = name.clone();
        let mut n = 2;
        while gesehen.contains(&neu) {
            neu = format!("{name} ({n})");
            n += 1;
        }
        gesehen.push(neu);
    }
    gesehen
}

#[cfg(test)]
mod mikrofon_tests {
    use super::*;

    #[test]
    fn gleiche_namen_werden_eindeutig() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            eindeutig(n(&["Headset", "Headset", "USB", "Headset"])),
            n(&["Headset", "Headset (2)", "USB", "Headset (3)"])
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_zeigt_nur_echte_eingaenge() {
        use cpal::{DeviceDescriptionBuilder, DeviceDirection, HostId};
        let pw = |name: &str, richtung, fabrik: &str| {
            DeviceDescriptionBuilder::new(name)
                .direction(richtung)
                .driver(fabrik)
                .build()
        };
        let quelle = pw(
            "Sennheiser Profile Mono",
            DeviceDirection::Input,
            "api.alsa.pcm.source",
        );
        let ausgang = pw("Lautsprecher", DeviceDirection::Duplex, "api.alsa.pcm.sink");
        let strom = pw("Firefox", DeviceDirection::Input, "client-node");
        let platzhalter = pw("default_input", DeviceDirection::Input, "");
        assert!(als_mikrofon(HostId::PipeWire, &quelle));
        assert!(!als_mikrofon(HostId::PipeWire, &ausgang));
        assert!(!als_mikrofon(HostId::PipeWire, &strom));
        assert!(!als_mikrofon(HostId::PipeWire, &platzhalter));

        let alsa = |id: &str| {
            DeviceDescriptionBuilder::new("HD-Audio Generic")
                .direction(DeviceDirection::Duplex)
                .driver(id)
                .build()
        };
        assert!(als_mikrofon(HostId::Alsa, &alsa("default")));
        assert!(als_mikrofon(HostId::Alsa, &alsa("sysdefault:CARD=Generic")));
        assert!(!als_mikrofon(HostId::Alsa, &alsa("hw:CARD=Generic,DEV=0")));
        assert!(!als_mikrofon(
            HostId::Alsa,
            &alsa("front:CARD=Generic,DEV=0")
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_zeigt_nur_echte_ausgaenge() {
        use cpal::{DeviceDescriptionBuilder, DeviceDirection, HostId};
        let pw = |name: &str, richtung, fabrik: &str| {
            DeviceDescriptionBuilder::new(name)
                .direction(richtung)
                .driver(fabrik)
                .build()
        };
        let sink = pw("Lautsprecher", DeviceDirection::Duplex, "api.alsa.pcm.sink");
        let stream = pw("Firefox", DeviceDirection::Output, "client-node");
        let platzhalter = pw("default_sink", DeviceDirection::Duplex, "");
        let monitor = pw(
            "Monitor of Lautsprecher",
            DeviceDirection::Input,
            "api.alsa.pcm.source",
        );
        assert!(als_ausgabe(HostId::PipeWire, &sink));
        assert!(!als_ausgabe(HostId::PipeWire, &stream));
        assert!(!als_ausgabe(HostId::PipeWire, &platzhalter));
        assert!(!als_ausgabe(HostId::PipeWire, &monitor));
        // Ohne PipeWire (ALSA) keine Auswahl: nur die Standardausgabe.
        let alsa = |id: &str| {
            DeviceDescriptionBuilder::new("HD-Audio Generic")
                .direction(DeviceDirection::Duplex)
                .driver(id)
                .build()
        };
        assert!(!als_ausgabe(HostId::Alsa, &alsa("default")));
    }
}

/// Das Mikrofon mit diesem Anzeigenamen, frisch beim Host gesucht (nach einem
/// Gerätewechsel sind alte Handles ungültig).
pub fn mikrofon_suchen(name: &str) -> Option<cpal::Device> {
    mikrofone()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, d)| d)
}

/// Der Name des Standardeingangs, wie er in [`mikrofone`] steht. `None`, wenn
/// er sich nicht zuordnen lässt (PipeWire: „Standard“ ist dort ein Platzhalter,
/// der dem Desktop folgt) — dann nimmt die Aufnahme einfach den Standard.
pub fn mikrofon_standard() -> Option<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let d = mikrofon_host().default_input_device()?;
    let name = d.description().ok()?.name().trim().to_string();
    mikrofone().into_iter().map(|(n, _)| n).find(|n| *n == name)
}

/// Was mit dem Text passiert ist — damit die Oberfläche Wahres sagt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zustellung {
    Eingefuegt,
    Getippt,
    /// Nur in der Zwischenablage: Einfügen ging nicht, der Nutzer muss selbst einfügen.
    Zwischenablage,
    Fehler(String),
}

/// Bringt `text` in die App mit dem Fokus — oder, wenn `ziel` gesetzt ist, in
/// diese App (sie wird kurz nach vorn geholt; mit `zurueck` danach wieder die
/// vorige). Blockiert (Tippen dauert) — nie auf dem Oberflächen-Thread aufrufen.
/// Ein ureq-Agent mit funktionierendem TLS. Unter Windows nutzt ureq
/// `native-tls` (schannel), und ureq 2 setzt den Connector dort nicht selbst:
/// ohne `tls_connector` scheitert jede HTTPS-Anfrage mit „no TLS backend is
/// configured“. macOS und Linux bringen rustls mit.
pub fn http_agent() -> ureq::AgentBuilder {
    let agent = ureq::AgentBuilder::new();
    #[cfg(target_os = "windows")]
    let agent = match native_tls::TlsConnector::new() {
        Ok(tls) => agent.tls_connector(std::sync::Arc::new(tls)),
        Err(fehler) => {
            crate::protokoll::schreiben(&format!("TLS nicht verfügbar: {fehler}"));
            agent
        }
    };
    agent
}

pub fn zustellen(
    text: &str,
    art: Einfuegen,
    enter: bool,
    ziel: Option<&str>,
    zurueck: bool,
) -> Zustellung {
    let text = text.trim();
    if text.is_empty() {
        return Zustellung::Fehler("Kein Text.".into());
    }
    plattform::zustellen(text, art, enter, ziel, zurueck)
}

/// Laufende Apps mit Fenster als (Name, Kennung) — für die feste Ziel-App.
/// Leer, wo das System das nicht hergibt (Linux/Wayland).
pub fn laufende_apps() -> Vec<(String, String)> {
    plattform::laufende_apps()
}

/// Ein kurzer, leiser Ton bei Start (`true`) und Stopp einer Aufnahme — auf
/// jedem System derselbe ([`tonfeder_domain::klang`]), über die
/// Standardausgabe gespielt. Kehrt sofort zurück; Fehler werden nur
/// protokolliert (dann bleibt es eben still).
pub fn ton(start: bool) {
    let hinweis = if start { Hinweis::Start } else { Hinweis::Ende };
    let faden = std::thread::Builder::new()
        .name("tonfeder-klang".into())
        .spawn(move || {
            if let Err(f) = klang_spielen(hinweis) {
                crate::protokoll!("klang: {f}");
            }
        });
    if let Err(f) = faden {
        crate::protokoll!("klang: kein Faden ({f})");
    }
}

/// Spielt den Hinweis auf der Standardausgabe und wartet, bis er verklungen ist.
fn klang_spielen(hinweis: Hinweis) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let geraet = mikrofon_host()
        .default_output_device()
        .ok_or("kein Ausgabegeraet")?;
    let config = geraet.default_output_config().map_err(|e| e.to_string())?;
    let kanaele = (config.channels() as usize).max(1);
    let proben = Arc::new(klang::proben(hinweis, config.sample_rate()));
    let sc: cpal::StreamConfig = config.into();
    macro_rules! bauen {
        ($t:ty) => {{
            let proben = proben.clone();
            let mut pos = 0usize;
            geraet
                .build_output_stream(
                    sc.clone(),
                    move |d: &mut [$t], _| klang_fuellen(d, kanaele, &proben, &mut pos),
                    |f: cpal::Error| crate::protokoll!("klang: Stromfehler {f}"),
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
        f => return Err(format!("Audioformat {f:?} nicht unterstützt")),
    }?;
    strom.play().map_err(|e| e.to_string())?;
    // Klang plus Puffer des Geräts, dann den Strom schließen.
    std::thread::sleep(Duration::from_millis(klang::LAENGE_MS as u64 + 250));
    drop(strom);
    Ok(())
}

/// Schreibt die nächsten Proben des Klangs in alle Kanäle, danach Stille.
fn klang_fuellen<T: SizedSample + FromSample<f32>>(
    daten: &mut [T],
    kanaele: usize,
    proben: &[f32],
    pos: &mut usize,
) {
    for rahmen in daten.chunks_mut(kanaele) {
        let v = proben.get(*pos).copied().unwrap_or(0.0);
        *pos += 1;
        for k in rahmen.iter_mut() {
            *k = T::from_sample(v);
        }
    }
}

/// Mit verstecktem Fenster verschwindet Tonfeder aus dem Dock und lebt nur in
/// der Menüleiste; beim Zeigen kommt es zurück (nur macOS).
/// Linux: Stand der globalen Taste beim Desktop-Portal; sonst immer `Aus`.
pub fn portal_stand() -> tonfeder_domain::ptt::PortalStand {
    #[cfg(target_os = "linux")]
    {
        linux::portal_stand()
    }
    #[cfg(not(target_os = "linux"))]
    {
        tonfeder_domain::ptt::PortalStand::Aus
    }
}

/// Linux: den Desktop-Dialog für die Portal-Taste erneut öffnen (Fallback,
/// wenn evdev nicht lesbar ist). Auf anderen Plattformen ohne Wirkung.
pub fn portal_neu_fragen() {
    #[cfg(target_os = "linux")]
    linux::portal_neu_fragen();
}

/// Linux: Tonfeder läuft über XWayland (X11), wenn es das gibt. Wayland
/// selbst erlaubt keinem Fenster, sich zu verstecken (winit: `set_visible`
/// ist dort leer) und kein minimiertes Fenster zurückzuholen — Schließen in
/// den Infobereich ginge also nicht. `TONFEDER_WAYLAND=1` erzwingt Wayland.
pub fn x11_bevorzugen() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_some()
        && std::env::var_os("TONFEDER_WAYLAND").is_none()
}

/// Lässt sich das Fenster verstecken (Schließen → Infobereich)? Nur unter
/// reinem Wayland nicht; dann wird stattdessen minimiert.
pub fn fenster_versteckbar() -> bool {
    !cfg!(target_os = "linux") || x11_bevorzugen() || std::env::var_os("WAYLAND_DISPLAY").is_none()
}

pub fn im_dock(zeigen: bool) {
    plattform::im_dock(zeigen)
}

/// Startet Tonfeder beim Anmelden?
pub fn beim_anmelden() -> bool {
    plattform::beim_anmelden()
}

pub fn beim_anmelden_setzen(an: bool) -> Result<(), String> {
    plattform::beim_anmelden_setzen(an)
}

/// Einmal beim Start: übernimmt Autostart-Einträge aus der DictaFlow-Zeit auf
/// den neuen Namen. Linux: die alte Desktop-Datei bzw. Markierung; Windows: der
/// alte Run-Wert. macOS: SMAppService hängt an der Bündel-ID, nichts zu tun
/// (siehe `mac::autostart_uebernehmen`).
pub fn autostart_uebernehmen() {
    plattform::autostart_uebernehmen()
}

/// In die Zwischenablage legen (Knopf „Kopieren“).
pub fn kopieren(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text.to_string()))
        .is_ok()
}

/// Darf Tonfeder Tasten beobachten und in andere Apps tippen?
pub fn freigabe() -> bool {
    plattform::freigabe()
}

/// Fragt nach der Freigabe bzw. öffnet die passende Systemeinstellung.
/// Unter Linux: fügt den Nutzer der Gruppe „input“ hinzu (`pkexec`) und
/// meldet `Err`, wenn das nicht klappt (z. B. abgebrochen).
/// Linux: darf die Taste ohne Lesezugriff über das Desktop-Portal laufen?
/// Sonst ohne Wirkung.
pub fn kurzbefehl_erlauben(an: bool) {
    #[cfg(target_os = "linux")]
    linux::kurzbefehl_erlauben(an);
    #[cfg(not(target_os = "linux"))]
    let _ = an;
}

pub fn freigabe_anfragen() -> Result<(), String> {
    plattform::freigabe_anfragen()
}

/// Hat Tonfeder die Mikrofonfreigabe des Systems? `None`, wo es keine gibt
/// oder noch nicht gefragt wurde. Nur macOS kennt sie.
pub fn mikrofon_erlaubt() -> Option<bool> {
    #[cfg(target_os = "macos")]
    return mac::mikrofon_erlaubt();
    #[cfg(not(target_os = "macos"))]
    None
}

/// Öffnet die Mikrofon-Einstellungen des Systems.
pub fn mikrofon_einstellungen() {
    plattform::mikrofon_einstellungen()
}

/// Verschiebung der Ortszeit gegen UTC in Sekunden (inkl. Sommerzeit).
pub fn ortsversatz() -> i64 {
    plattform::ortsversatz()
}

/// Öffnet eine Datei oder einen Ordner mit dem Standardprogramm.
pub fn oeffnen(pfad: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        // `start` mit leerem Titel; das Ziel kommt als eigenes Argument, damit
        // Pfade mit Leerzeichen erhalten bleiben.
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(pfad)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(pfad).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        // Im Flatpak läuft `xdg-open` über `flatpak-spawn --host`.
        plattform::oeffnen(pfad);
    }
}

/// Windows: die Raw-Input-Anmeldung der Fensterschicht (winit) zurücknehmen,
/// sonst erreichen die globalen Tastenhaken nichts. Einmal nach dem Bau des
/// Fensters aufrufen; auf Mac und Linux ohne Wirkung.
pub fn rohe_eingabe_abmelden() {
    #[cfg(target_os = "windows")]
    plattform::rohe_eingabe_abmelden();
}

/// Startet die App neu (nach einer neuen Freigabe nötig).
pub fn neu_starten() -> ! {
    if let Ok(ich) = std::env::current_exe() {
        let _ = std::process::Command::new(ich)
            .args(std::env::args().skip(1))
            .spawn();
    }
    std::process::exit(0)
}

/// Die globale Push-to-Talk-Taste. Ereignisse kommen über den Kanal; `wecken`
/// sorgt dafür, dass die Oberfläche sie sofort abholt.
pub struct Tasten {
    innen: plattform::Tasten,
}

impl Tasten {
    pub fn starten(
        taste: Taste,
        ziel: std::sync::mpsc::Sender<Ereignis>,
        wecken: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        plattform::Tasten::starten(taste, ziel, wecken).map(|innen| Self { innen })
    }

    /// Ist die Taste laut System gerade unten? `None`: lässt sich nicht sagen.
    pub fn unten(&self) -> Option<bool> {
        self.innen.unten()
    }
}

/// Wartet auf die nächste Taste oder Maustaste (Einstellung „Taste aufnehmen“).
/// Esc meldet `None`. `None` als Rückgabe: die Plattform kann das nicht
/// (unter Linux nur im Portal-Fallback, wenn kein Gerät lesbar ist).
pub struct Lauscher {
    #[cfg(target_os = "macos")]
    _innen: mac::Lauscher,
    #[cfg(target_os = "windows")]
    _innen: windows::Lauscher,
    #[cfg(target_os = "linux")]
    _innen: linux::Lauscher,
}

impl Lauscher {
    #[cfg(target_os = "macos")]
    pub fn starten(
        ziel: std::sync::mpsc::Sender<Option<Taste>>,
        wecken: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        mac::Lauscher::starten(ziel, wecken).map(|_innen| Self { _innen })
    }

    #[cfg(target_os = "windows")]
    pub fn starten(
        ziel: std::sync::mpsc::Sender<Option<Taste>>,
        wecken: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        windows::Lauscher::starten(ziel, wecken).map(|_innen| Self { _innen })
    }

    #[cfg(target_os = "linux")]
    pub fn starten(
        ziel: std::sync::mpsc::Sender<Option<Taste>>,
        wecken: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        linux::Lauscher::starten(ziel, wecken).map(|_innen| Self { _innen })
    }
}

/// Fensterknöpfe auf die Mittellinie des Kopfes setzen (nur macOS, sonst nichts).
pub fn fensterknoepfe(fenster: &dyn raw_window_handle::HasWindowHandle, kopf: f64, einzug: f64) {
    plattform::fensterknoepfe(fenster, kopf, einzug)
}

/// Farben der Anzeige als sRGB 0…1 (die Oberfläche reicht sie aus den Tokens herein).
#[derive(Debug, Clone, Copy)]
pub struct AnzeigeFarben {
    pub flaeche: [f32; 4],
    pub rand: [f32; 4],
    pub titel: [f32; 4],
    pub text: [f32; 4],
    pub leer: [f32; 4],
    pub akzent: [f32; 4],
    pub warnung: [f32; 4],
}

/// Die kleine Anzeige beim Diktieren in andere Apps, als natives,
/// nicht aktivierendes Fenster. `None`: die Plattform hat keine — die
/// Oberfläche zeichnet dann selbst eine.
pub struct Anzeige {
    #[cfg(target_os = "macos")]
    innen: mac::Anzeige,
    #[cfg(target_os = "windows")]
    innen: windows_anzeige::Anzeige,
}

impl Anzeige {
    #[cfg(target_os = "macos")]
    pub fn neu() -> Option<Self> {
        mac::Anzeige::neu().map(|innen| Self { innen })
    }

    #[cfg(target_os = "windows")]
    pub fn neu() -> Option<Self> {
        windows_anzeige::Anzeige::neu().map(|innen| Self { innen })
    }

    #[cfg(target_os = "linux")]
    pub fn neu() -> Option<Self> {
        None
    }

    #[allow(unused_variables)]
    pub fn zeigen(
        &mut self,
        titel: &str,
        text: &str,
        leer: bool,
        erkennt: bool,
        puls: f32,
        f: &AnzeigeFarben,
    ) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        self.innen.zeigen(titel, text, leer, erkennt, puls, f);
    }

    pub fn verbergen(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        self.innen.verbergen();
    }
}

// MARK: Systemton (Loopback) für Gespräche

/// Gemeinsamer Puffer des Systemtons: 16 kHz mono, wie das Mikrofon.
#[derive(Default)]
pub(crate) struct SystemtonPuffer {
    pub proben: Vec<f32>,
    pub umrechner: Option<Umrechner>,
    pub fehler: Option<String>,
    pub beendet: bool,
    /// Zeitanker der Systemton-Probe 0 (16-kHz-Zählung), gesetzt beim ersten
    /// Callback mit Daten.
    pub start: Option<Instant>,
    /// Hält die Zählung an der Uhr (nur [`systemton_anhaengen_zeittreu`]).
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub gleichlauf: Option<zeitachse::Gleichlauf>,
}

/// Ein Rahmen (alle Kanäle einer Probe) auf Mono: Mittel nur über die Kanäle,
/// auf denen etwas liegt. Windows-Treiber melden oft 6 oder 8 Kanäle (5.1/7.1),
/// Sprache liegt aber nur links und rechts — durch alle geteilt käme sie mit
/// einem Viertel der Lautstärke an. NaN/Inf zählen als Stille.
pub(crate) fn abmischen(rahmen: impl Iterator<Item = f32>) -> f32 {
    let (summe, n) = rahmen
        .filter(|v| v.is_finite() && *v != 0.0)
        .fold((0.0f32, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 {
        0.0
    } else {
        summe / n as f32
    }
}

/// Spitzenpegel in dB (0 dB = Vollaussteuerung; Stille = −120). Nur fürs
/// Protokoll und die Anzeige: sagt, ob überhaupt Ton ankommt.
pub fn spitze_db(proben: &[f32]) -> f32 {
    let spitze = proben
        .iter()
        .filter(|v| v.is_finite())
        .fold(0.0f32, |m, v| m.max(v.abs()));
    if spitze <= 1e-6 {
        -120.0
    } else {
        20.0 * spitze.log10()
    }
}

fn mono<T>(daten: &[T], kanaele: usize) -> Vec<f32>
where
    T: Sample + SizedSample,
    f32: FromSample<T>,
{
    daten
        .chunks(kanaele.max(1))
        .map(|f| abmischen(f.iter().map(|&s| f32::from_sample(s))))
        .collect()
}

/// Mischt `daten` auf Mono, filtert NaN/Inf, rechnet auf 16 kHz um und hängt
/// unter der Sperre an `p` an. Genutzt von den Audio-Callbacks der Plattform.
pub(crate) fn systemton_anhaengen<T>(
    daten: &[T],
    p: &Arc<Mutex<SystemtonPuffer>>,
    kanaele: usize,
    rate: u32,
) where
    T: Sample + SizedSample,
    f32: FromSample<T>,
{
    let mono = mono(daten, kanaele);
    let Ok(mut g) = p.lock() else { return };
    if g.beendet {
        return;
    }
    if g.start.is_none() && !daten.is_empty() {
        // Probe 0 dieses ersten Callbacks liegt `n_roh` Geräte-Proben zurück.
        let n_roh = daten.len() / kanaele.max(1);
        g.start = Some(Instant::now() - Duration::from_secs_f64(n_roh as f64 / rate.max(1) as f64));
    }
    let Some(neu) = g.umrechner.as_mut().map(|u| u.verarbeiten(&mono)) else {
        return;
    };
    g.proben.extend(neu);
}

/// Wie [`systemton_anhaengen`], aber die Probenzahl bleibt an der Uhr: was das
/// Gerät ausließ, wird Stille (siehe [`zeitachse::Gleichlauf`]). `aufnahme` ist
/// die Aufnahmezeit des ersten Rahmens auf der Geräteuhr. Nach einer sehr
/// langen Lücke bekommt der Puffer einen neuen `start`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn systemton_anhaengen_zeittreu<T>(
    daten: &[T],
    aufnahme: Duration,
    jetzt: Instant,
    p: &Arc<Mutex<SystemtonPuffer>>,
    kanaele: usize,
    rate: u32,
) where
    T: Sample + SizedSample,
    f32: FromSample<T>,
{
    use zeitachse::{Ausgleich, Gleichlauf};
    if daten.is_empty() {
        return;
    }
    let mut mono = mono(daten, kanaele);
    let Ok(mut g) = p.lock() else { return };
    if g.beendet {
        return;
    }
    let lauf = g.gleichlauf.get_or_insert_with(|| Gleichlauf::neu(rate));
    let ausgleich = lauf.paket(aufnahme, jetzt, mono.len());
    let start = lauf.start();
    match ausgleich {
        Ausgleich::Keiner => {}
        Ausgleich::Stille(n) => {
            mono.splice(0..0, std::iter::repeat_n(0.0, n));
        }
        Ausgleich::Weg(n) => {
            mono.drain(..n.min(mono.len()));
        }
        Ausgleich::Neu => {
            g.umrechner = Some(Umrechner::neu(rate, TARGET_RATE));
            g.proben.clear();
        }
    }
    g.start = start;
    let Some(neu) = g.umrechner.as_mut().map(|u| u.verarbeiten(&mono)) else {
        return;
    };
    g.proben.extend(neu);
}

/// Ist der Strom nach dieser Meldung tot? Ein Aussetzer (`Xrun`) oder fehlende
/// Echtzeit-Priorität ist nur ein Hinweis: der Strom läuft weiter und darf
/// nicht abgeschaltet werden.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn strom_ist_tot(art: cpal::ErrorKind) -> bool {
    !matches!(
        art,
        cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged
    )
}

/// Warum der Systemton nicht verfügbar ist; `None` heißt: verfügbar. Auf dem
/// Mac braucht er macOS 14.2 (Core-Audio-Prozess-Taps); davor meldet die
/// Schnittstelle das ehrlich.
pub fn systemton_hinweis() -> Option<&'static str> {
    plattform::systemton_hinweis()
}

/// Ein laufender Systemton-Strom — auf Linux ein cpal-Strom, auf dem Mac ein
/// Core-Audio-Prozess-Tap, sonst ein Lesefaden. Alle kennen nur „anhalten“.
pub(crate) enum SystemtonStrom {
    #[cfg(target_os = "linux")]
    Cpal(cpal::Stream),
    #[cfg(target_os = "macos")]
    Mac(mac::ProzessTap),
    /// Ein eigener Faden, der selbst liest (PipeWire-Ziel unter Linux,
    /// Loopback unter Windows).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Faden(LeseFaden),
}

impl SystemtonStrom {
    fn anhalten(&self) {
        match self {
            #[cfg(target_os = "linux")]
            SystemtonStrom::Cpal(s) => {
                let _ = s.pause();
            }
            #[cfg(target_os = "macos")]
            SystemtonStrom::Mac(p) => p.anhalten(),
            SystemtonStrom::Faden(f) => f.anhalten(),
        }
    }
}

/// Ein Lesefaden mit Stoppsignal: `anhalten` setzt das Signal und wartet, bis
/// der Faden seinen letzten Puffer abgegeben hat.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) struct LeseFaden {
    pub stopp: Arc<std::sync::atomic::AtomicBool>,
    pub faden: Mutex<Option<std::thread::JoinHandle<()>>>,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl LeseFaden {
    /// Startet `lesen(stopp)` auf einem eigenen Faden. `lesen` öffnet die
    /// Quelle, meldet über `bereit` Erfolg oder Fehler und liest dann, bis
    /// `stopp` gesetzt ist. Kehrt zurück, sobald `bereit` geantwortet hat.
    pub fn starten(
        name: &str,
        lesen: impl FnOnce(Arc<std::sync::atomic::AtomicBool>, std::sync::mpsc::Sender<Result<(), String>>)
            + Send
            + 'static,
    ) -> Result<LeseFaden, String> {
        let stopp = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (bereit_tx, bereit) = std::sync::mpsc::channel();
        let s = Arc::clone(&stopp);
        let faden = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || lesen(s, bereit_tx))
            .map_err(|e| format!("{name}: Faden startet nicht ({e})"))?;
        match bereit.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(LeseFaden {
                stopp,
                faden: Mutex::new(Some(faden)),
            }),
            Ok(Err(f)) => {
                let _ = faden.join();
                Err(f)
            }
            Err(_) => {
                stopp.store(true, std::sync::atomic::Ordering::SeqCst);
                Err(format!("{name}: keine Antwort beim Öffnen"))
            }
        }
    }

    pub fn anhalten(&self) {
        self.stopp.store(true, std::sync::atomic::Ordering::SeqCst);
        let faden = self.faden.lock().ok().and_then(|mut f| f.take());
        if let Some(f) = faden {
            let _ = f.join();
        }
    }
}

/// Wem der Systemton zuhört.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemtonZiel {
    /// Was ein Ausgabegerät abspielt (`None` = alles bzw. Standardausgabe).
    Ausgang(Option<String>),
    /// Eine ausdrücklich gewählte Gesprächsquelle darf nicht still auf einen anderen Ausgang wechseln.
    Gespraechsausgang(String),
    /// Nur ein Programm ([`tonfeder_domain::mithoeren::Programm::kennung`]).
    Programm(String),
}

/// macOS: Helfer-Prozesse spielen oft den Ton ihres Programms ab (Chrome über
/// `com.google.Chrome.helper`, „Google Chrome Helper (Renderer)“). Sie gehören
/// zum Programm: Kennung und Name ohne den Helfer-Teil.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn programm_kennung(bundle: &str) -> &str {
    match bundle.to_ascii_lowercase().find(".helper") {
        Some(i) => &bundle[..i],
        None => bundle,
    }
}

/// Wie [`programm_kennung`], für den Anzeigenamen („… Helper (Renderer)“).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn programm_name(name: &str) -> &str {
    match name.find(" Helper") {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// Windows: Browser spielen ihren Ton aus Kindprozessen ab. Der Prozess-
/// Loopback nimmt den ganzen Baum ab einer Wurzel; Wurzel ist der oberste
/// Vorfahr mit derselben Programmdatei. `prozesse`: (PID, Eltern-PID, Datei).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn wurzel_prozess(prozesse: &[(u32, u32, String)], pid: u32) -> u32 {
    let datei = |p: u32| {
        prozesse
            .iter()
            .find(|x| x.0 == p)
            .map(|x| x.2.to_ascii_lowercase())
    };
    let Some(eigene) = datei(pid) else {
        return pid;
    };
    let mut wurzel = pid;
    // Höchstens so viele Schritte wie Prozesse: PIDs können sich im Kreis
    // zeigen, wenn ein Elternprozess längst beendet und die PID neu vergeben ist.
    for _ in 0..prozesse.len() {
        let Some(eltern) = prozesse.iter().find(|x| x.0 == wurzel).map(|x| x.1) else {
            break;
        };
        if eltern == wurzel || datei(eltern).as_deref() != Some(eigene.as_str()) {
            break;
        }
        wurzel = eltern;
    }
    wurzel
}

/// Windows: Anzeigename aus der Programmdatei („firefox.exe“ → „Firefox“).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn exe_anzeige(datei: &str) -> String {
    let stamm = datei
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(datei)
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    let mut z = stamm.chars();
    match z.next() {
        Some(erster) => erster.to_uppercase().chain(z).collect(),
        None => datei.to_string(),
    }
}

/// Programme, die gerade Ton abspielen (oder abspielen könnten), nach Namen
/// sortiert. Leer, wo das System das nicht hergibt.
pub fn programme() -> Vec<tonfeder_domain::mithoeren::Programm> {
    let mut liste = plattform::programme();
    liste.sort_by_key(|p| p.name.to_lowercase());
    liste.dedup_by(|a, b| a.kennung == b.kennung);
    liste
}

/// Eine laufende Aufnahme des Systemtons (das, was der Rechner abspielt).
/// Gleiche Schnittstelle wie [`crate::aufnahme::Aufnahme`]: das Gerät wird in
/// einem eigenen Thread geöffnet, Proben sind sofort unter einer Sperre da.
pub struct Systemton {
    geteilt: Arc<Mutex<SystemtonPuffer>>,
    stopp: Sender<()>,
    /// Meldet, wenn die Ströme angehalten sind und alles abgegeben ist.
    fertig: std::sync::mpsc::Receiver<()>,
}

/// So lange wartet [`Systemton::beenden`] höchstens auf den letzten Rest.
const SYSTEMTON_ENDE_MAX: Duration = Duration::from_secs(2);

impl Systemton {
    /// Startet den Systemton-Mitschnitt der Standardausgabe und kehrt sofort
    /// zurück. Fehler (etwa „Systemton auf dem Mac folgt“) meldet
    /// [`Systemton::fehler`] kurz später.
    pub fn starten() -> Result<Systemton, String> {
        Self::starten_fuer(None)
    }

    /// Wie [`Systemton::starten`], aber nur auf dem gewählten Ausgabegeraet
    /// (`None` = Standardausgabe). Fehlt das Gerät, nimmt es die
    /// Standardausgabe und vermerkt das im Protokoll (wie beim Mikrofon-Ersatz).
    pub fn starten_fuer(geraet: Option<&str>) -> Result<Systemton, String> {
        Self::starten_mit(SystemtonZiel::Ausgang(geraet.map(str::to_string)))
    }

    /// Startet den Systemton für ein Ausgabegerät oder nur ein Programm.
    pub fn starten_mit(ziel: SystemtonZiel) -> Result<Systemton, String> {
        let geteilt = Arc::new(Mutex::new(SystemtonPuffer {
            proben: Vec::with_capacity(TARGET_RATE as usize * 60),
            umrechner: None,
            fehler: None,
            beendet: false,
            start: None,
            gleichlauf: None,
        }));
        let (stopp, warten) = std::sync::mpsc::channel::<()>();
        let (fertig_tx, fertig) = std::sync::mpsc::channel::<()>();
        let g = Arc::clone(&geteilt);
        std::thread::Builder::new()
            .name("systemton".into())
            .spawn(move || {
                let geoeffnet = match &ziel {
                    SystemtonZiel::Ausgang(geraet) => {
                        plattform::systemton_oeffnen(&g, geraet.as_deref(), true)
                    }
                    SystemtonZiel::Gespraechsausgang(name) => {
                        plattform::systemton_oeffnen(&g, Some(name), false)
                    }
                    SystemtonZiel::Programm(kennung) => plattform::programm_oeffnen(&g, kennung),
                };
                match geoeffnet {
                    Ok(strom) => {
                        let _ = warten.recv();
                        // Unter Windows gibt der Mischfaden hier seinen Rest ab.
                        strom.anhalten();
                        drop(strom);
                        let _ = fertig_tx.send(());
                    }
                    Err(f) => {
                        crate::protokoll!("systemton: {f}");
                        if let Ok(mut x) = g.lock() {
                            x.fehler = Some(f);
                        }
                    }
                }
            })
            .map_err(|e| format!("Systemton-Thread startet nicht: {e}"))?;
        Ok(Systemton {
            geteilt,
            stopp,
            fertig,
        })
    }

    /// Ließ sich der Systemton nicht öffnen? Einmalig abholen.
    pub fn fehler(&self) -> Option<String> {
        self.geteilt.lock().ok().and_then(|mut g| g.fehler.take())
    }

    /// Zeitanker der Systemton-Probe 0 (16-kHz-Zählung); `None`, solange noch
    /// kein Puffer eingetroffen ist.
    pub fn start(&self) -> Option<Instant> {
        self.geteilt.lock().ok().and_then(|g| g.start)
    }

    /// Anzahl der 16-kHz-Proben bisher.
    pub fn anzahl(&self) -> usize {
        self.geteilt.lock().map(|g| g.proben.len()).unwrap_or(0)
    }

    pub fn sekunden(&self) -> f64 {
        self.anzahl() as f64 / TARGET_RATE as f64
    }

    /// Ab `index` bis jetzt.
    pub fn stueck(&self, index: usize) -> Vec<f32> {
        self.geteilt
            .lock()
            .map(|g| {
                g.proben
                    .get(index..)
                    .map(<[f32]>::to_vec)
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    /// Holt die neuen Proben ab und leert den Puffer (Gespräche und Mithören
    /// laufen stundenlang). Nicht mit [`Systemton::stueck`] mischen: dessen
    /// Index zählt ab Beginn.
    pub fn abholen(&self) -> Vec<f32> {
        self.geteilt
            .lock()
            .map(|mut g| std::mem::take(&mut g.proben))
            .unwrap_or_default()
    }

    /// Beendet die Aufnahme und gibt alles noch nicht Abgeholte als 16 kHz
    /// mono zurück.
    pub fn beenden(self) -> Vec<f32> {
        let _ = self.stopp.send(());
        // Erst den Rest abwarten (Windows: Mischer), sonst fehlte das Ende
        // der Spur „Andere“ — höchstens kurz, ein hängendes Gerät hält nicht auf.
        let _ = self.fertig.recv_timeout(SYSTEMTON_ENDE_MAX);
        let Ok(mut g) = self.geteilt.lock() else {
            return Vec::new();
        };
        g.beendet = true;
        let rest = g
            .umrechner
            .as_mut()
            .map(Umrechner::abschliessen)
            .unwrap_or_default();
        g.proben.extend(rest);
        std::mem::take(&mut g.proben)
    }
}

#[cfg(test)]
mod abmisch_tests {
    use super::*;

    #[test]
    fn abmischen_teilt_nur_durch_kanaele_mit_ton() {
        // Stereo wie bisher: Mittel aus links und rechts.
        assert_eq!(abmischen([0.2, 0.4].into_iter()), 0.3);
        // 7.1 mit Sprache nur vorn links/rechts: volle Lautstärke statt ¼.
        let rahmen = [0.4, 0.4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(abmischen(rahmen.into_iter()), 0.4);
        // Stille bleibt Stille, NaN/Inf zählen nicht.
        assert_eq!(abmischen([0.0; 6].into_iter()), 0.0);
        assert_eq!(abmischen([f32::NAN, 0.5, f32::INFINITY].into_iter()), 0.5);
        assert_eq!(abmischen(std::iter::empty()), 0.0);
    }

    #[test]
    fn anhaengen_mischt_mehrkanal_ohne_pegelverlust() {
        let p = Arc::new(Mutex::new(SystemtonPuffer {
            proben: Vec::new(),
            umrechner: Some(Umrechner::neu(TARGET_RATE, TARGET_RATE)),
            fehler: None,
            beendet: false,
            start: None,
            gleichlauf: None,
        }));
        // 1 600 Rahmen 8-kanalig, Ton nur auf den ersten beiden Kanälen.
        let daten: Vec<f32> = (0..1_600)
            .flat_map(|_| [0.5f32, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
            .collect();
        systemton_anhaengen(&daten, &p, 8, TARGET_RATE);
        let g = p.lock().unwrap();
        assert!(g.start.is_some());
        assert!(!g.proben.is_empty());
        assert!(spitze_db(&g.proben) > -7.0, "{}", spitze_db(&g.proben));
    }

    #[test]
    fn spitze_db_misst() {
        assert_eq!(spitze_db(&[]), -120.0);
        assert_eq!(spitze_db(&[0.0, 0.0]), -120.0);
        assert!((spitze_db(&[0.0, -1.0]) - 0.0).abs() < 1e-4);
        assert!((spitze_db(&[0.1]) + 20.0).abs() < 1e-3);
    }
}

/// Nur bei automatischer Auswahl darf ein fehlendes Gerät ersetzt werden.
fn ausgang_pruefen<T>(
    name: &str,
    geraet: Option<T>,
    ersatz_erlaubt: bool,
) -> Result<Option<T>, String> {
    if geraet.is_none() && !ersatz_erlaubt {
        return Err(format!(
            "Der gewählte Ausgang „{name}“ fehlt. Wähle das Gerät der Gesprächs-App."
        ));
    }
    Ok(geraet)
}

#[test]
fn gespraech_wechselt_nicht_unbemerkt_die_quelle() {
    assert!(ausgang_pruefen::<()>("Headset", None, false).is_err());
    assert_eq!(ausgang_pruefen::<()>("Headset", None, true), Ok(None));
    assert_eq!(ausgang_pruefen("Headset", Some(1), false), Ok(Some(1)));
}

#[cfg(test)]
mod tests {
    /// Fängt genau den Windows-Fehler „no TLS backend is configured“: ohne
    /// TLS-Connector meldet ureq `UnknownScheme`. Fehlt das Netz, kommt eine
    /// andere Fehlerart, und der Test besteht trotzdem.
    #[test]
    fn https_hat_ein_tls_backend() {
        let agent = super::http_agent()
            .timeout_connect(std::time::Duration::from_secs(10))
            .build();
        if let Err(ureq::Error::Transport(fehler)) = agent.head("https://huggingface.co").call() {
            assert_ne!(
                fehler.kind(),
                ureq::ErrorKind::UnknownScheme,
                "kein TLS-Backend: {fehler}"
            );
        }
    }
}

#[cfg(test)]
mod systemton_ende_tests {
    use super::*;

    /// Ein Systemton ohne Gerät: der „Strom“ ist ein Faden, der auf `stopp`
    /// wartet und dann wie der Windows-Mischer seinen Rest abgibt.
    fn systemton_mit_rest(verzoegerung: Duration, melden: bool) -> Systemton {
        let geteilt = Arc::new(Mutex::new(SystemtonPuffer {
            proben: vec![0.1; 10],
            umrechner: None,
            fehler: None,
            beendet: false,
            start: None,
            gleichlauf: None,
        }));
        let (stopp, warten) = std::sync::mpsc::channel::<()>();
        let (fertig_tx, fertig) = std::sync::mpsc::channel::<()>();
        let g = Arc::clone(&geteilt);
        std::thread::spawn(move || {
            let _ = warten.recv();
            std::thread::sleep(verzoegerung);
            if let Ok(mut x) = g.lock() {
                x.proben.extend([0.5; 5]);
            }
            if melden {
                let _ = fertig_tx.send(());
            } else {
                // Hängt: hält den Sender offen, meldet nie.
                std::thread::sleep(Duration::from_secs(10));
                drop(fertig_tx);
            }
        });
        Systemton {
            geteilt,
            stopp,
            fertig,
        }
    }

    #[test]
    fn beenden_wartet_auf_den_rest_des_mischers() {
        let proben = systemton_mit_rest(Duration::from_millis(150), true).beenden();
        assert_eq!(proben.len(), 15, "der Rest des Mischers fehlt");
        assert_eq!(proben[14], 0.5);
    }

    #[test]
    fn abgeholtes_ist_weg_und_der_rest_kommt_beim_beenden() {
        let s = systemton_mit_rest(Duration::ZERO, true);
        assert_eq!(s.abholen().len(), 10);
        assert_eq!(s.anzahl(), 0);
        assert!(s.abholen().is_empty());
        assert_eq!(s.beenden(), vec![0.5; 5]);
    }

    #[test]
    fn wurzel_ist_der_oberste_gleiche_vorfahr() {
        let p = |pid, eltern, datei: &str| (pid, eltern, datei.to_string());
        let prozesse = [
            p(1, 0, "explorer.exe"),
            p(10, 1, "firefox.exe"),
            p(11, 10, "firefox.exe"),
            p(12, 11, "Firefox.exe"),
            p(20, 1, "spotify.exe"),
            // Kreis über neu vergebene PIDs: darf nicht hängen.
            p(30, 31, "a.exe"),
            p(31, 30, "a.exe"),
        ];
        assert_eq!(wurzel_prozess(&prozesse, 12), 10);
        assert_eq!(wurzel_prozess(&prozesse, 10), 10);
        assert_eq!(wurzel_prozess(&prozesse, 20), 20);
        assert_eq!(wurzel_prozess(&prozesse, 99), 99);
        let w = wurzel_prozess(&prozesse, 30);
        assert!(w == 30 || w == 31);
    }

    #[test]
    fn anzeige_aus_programmdatei() {
        assert_eq!(exe_anzeige("firefox.exe"), "Firefox");
        assert_eq!(exe_anzeige(r"C:\Programme\Spotify\Spotify.exe"), "Spotify");
        assert_eq!(exe_anzeige("msedge"), "Msedge");
    }

    #[test]
    fn helfer_gehoeren_zu_ihrem_programm() {
        assert_eq!(
            programm_kennung("com.google.Chrome.helper"),
            "com.google.Chrome"
        );
        assert_eq!(
            programm_kennung("com.google.Chrome.helper.Renderer"),
            "com.google.Chrome"
        );
        assert_eq!(
            programm_kennung("org.mozilla.firefox"),
            "org.mozilla.firefox"
        );
        assert_eq!(
            programm_name("Google Chrome Helper (Renderer)"),
            "Google Chrome"
        );
        assert_eq!(programm_name("Spotify"), "Spotify");
        assert_eq!(programm_name(" Helper"), " Helper");
    }

    #[test]
    fn lesefaden_liest_bis_zum_stopp() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let runden = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&runden);
        let f = LeseFaden::starten("test-lesen", move |stopp, bereit| {
            let _ = bereit.send(Ok(()));
            while !stopp.load(Ordering::SeqCst) {
                r.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
            }
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(30));
        f.anhalten();
        let n = runden.load(Ordering::SeqCst);
        assert!(n > 0);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(
            runden.load(Ordering::SeqCst),
            n,
            "läuft nach anhalten weiter"
        );
        // Zweimal anhalten schadet nicht.
        f.anhalten();
    }

    #[test]
    fn lesefaden_meldet_fehler_beim_oeffnen() {
        let f = LeseFaden::starten("test-fehler", |_, bereit| {
            let _ = bereit.send(Err("Quelle fehlt".into()));
        });
        assert_eq!(f.err().as_deref(), Some("Quelle fehlt"));
    }

    #[test]
    fn beenden_haengt_nicht_an_einem_haengenden_geraet() {
        let t = Instant::now();
        let proben = systemton_mit_rest(Duration::from_millis(0), false).beenden();
        assert!(t.elapsed() < SYSTEMTON_ENDE_MAX + Duration::from_millis(500));
        // Was bis dahin da war, kommt trotzdem zurück.
        assert!(proben.len() >= 10);
    }
}

/// Der Weg des Systemtons unter Windows ohne Gerät: Pakete mit Aufnahmezeit,
/// Aussetzer, Mischer, Echo-Filter.
#[cfg(test)]
mod zeittreu_tests {
    use super::zeitachse::Zeitmischer;
    use super::*;
    use crate::aec::{ref_minus_mic, Echounterdruecker};

    #[test]
    fn aussetzer_beendet_den_strom_nicht() {
        assert!(!strom_ist_tot(cpal::ErrorKind::Xrun));
        assert!(!strom_ist_tot(cpal::ErrorKind::RealtimeDenied));
        assert!(strom_ist_tot(cpal::ErrorKind::StreamInvalidated));
        assert!(strom_ist_tot(cpal::ErrorKind::DeviceNotAvailable));
    }

    fn leistung(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32
    }

    /// Senkung des Echos (dB) in den letzten 3 s, wenn dem Systemton
    /// unterwegs dreimal 100 ms fehlen. Das Echo kommt 40 ms nach dem Loopback.
    fn senkung(zeittreu: bool) -> f32 {
        const N: usize = 160; // 10 ms
        const PAKETE: usize = 1_000; // 10 s
        let mut x = 5u32;
        let boxen: Vec<f32> = (0..PAKETE * N)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                0.3 * ((x as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect();
        let mic: Vec<f32> = (0..boxen.len())
            .map(|i| if i < 640 { 0.0 } else { 0.5 * boxen[i - 640] })
            .collect();

        let t0 = Instant::now();
        let mut aec = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| Box::new(Echounterdruecker::neu(TARGET_RATE)))
            .unwrap()
            .join()
            .unwrap();
        aec.verankern(ref_minus_mic(t0, t0, TARGET_RATE));
        let p = Arc::new(Mutex::new(SystemtonPuffer {
            umrechner: Some(Umrechner::neu(TARGET_RATE, TARGET_RATE)),
            ..Default::default()
        }));
        let mut mischer = Zeitmischer::neu(t0, TARGET_RATE);
        let mut quelle = None;
        let mut aus = Vec::new();
        for i in 0..PAKETE {
            let zeit = Duration::from_millis(i as u64 * 10);
            let jetzt = t0 + zeit + Duration::from_millis(10);
            let stueck = i * N..(i + 1) * N;
            let fehlt = [200..210, 350..360, 500..510]
                .iter()
                .any(|l| l.contains(&i));
            if !fehlt {
                let daten = &boxen[stueck.clone()];
                if zeittreu {
                    systemton_anhaengen_zeittreu(daten, zeit, jetzt, &p, 1, TARGET_RATE);
                } else {
                    systemton_anhaengen(daten, &p, 1, TARGET_RATE);
                }
            }
            let neu = std::mem::take(&mut p.lock().unwrap().proben);
            let id = *quelle.get_or_insert_with(|| mischer.aufnehmen(t0));
            mischer.zufuegen(id, &neu);
            aus.extend(aec.stroeme(&mic[stueck], &mischer.mischen(jetzt)));
        }
        aus.extend(aec.abschliessen(&mischer.abschliessen()));
        assert_eq!(aus.len(), mic.len());
        let ab = 7 * TARGET_RATE as usize;
        10.0 * (leistung(&mic[ab..]) / leistung(&aus[ab..]).max(1e-20)).log10()
    }

    #[test]
    fn echo_sinkt_trotz_fehlender_pakete() {
        let ohne = senkung(false);
        let mit = senkung(true);
        eprintln!("Echo-Senkung nach Aussetzern: vorher {ohne:.1} dB, zeittreu {mit:.1} dB");
        assert!(mit > 15.0, "nur {mit:.1} dB");
        assert!(
            ohne < 10.0,
            "der Test stellt den Fehler nicht nach: {ohne:.1} dB"
        );
    }
}
