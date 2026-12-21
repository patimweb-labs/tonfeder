//! Mitschnitt eines Gesprächs: zwei Spuren, beide bei 16 kHz mono — „Mikro“
//! (das gewählte Mikrofon, wie beim Diktat) und „System“ (der Ton, den der
//! Rechner abspielt). Das Mikrofon wird mit AEC3 um das Echo des Systemtons
//! bereinigt (siehe [`crate::aec`]); beide Spuren werden an Sprechpausen in
//! [`Segment`]e geschnitten (`domain::pausen::gespraech_schnitt`).
//!
//! Der Mitschnitt kennt keine Erkennung: er liefert fertige Audio-Abschnitte
//! über [`Mitschnitt::takt`] bzw. [`Mitschnitt::beenden`] nach außen; die
//! Oberfläche gibt sie in ihren einen Erkennungs-Thread.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};

use tonfeder_domain::gespraech::{ANDERE, ICH};
use tonfeder_domain::pausen;

use crate::aec::Echounterdruecker;
use crate::aufnahme::{Umrechner, TARGET_RATE};
use crate::protokoll;
use crate::system::{mikrofon_host, Systemton, SystemtonZiel};

/// Eine Spur des Mitschnitts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spur {
    /// Das eigene Mikrofon („Ich“).
    Mikro,
    /// Der Systemton („Andere“).
    System,
}

impl Spur {
    pub fn sprecher_id(self) -> &'static str {
        match self {
            Spur::Mikro => ICH,
            Spur::System => ANDERE,
        }
    }
}

/// Ein fertig geschnittener Audio-Abschnitt einer Spur.
#[derive(Debug, Clone)]
pub struct Segment {
    pub spur: Spur,
    /// Millisekunden seit Gesprächsbeginn.
    pub start_ms: u64,
    pub ende_ms: u64,
    /// 16 kHz mono.
    pub proben: Vec<f32>,
}

/// Gemeinsamer Aufnahmepuffer ohne die 20-Minuten-Grenze des Diktats.
struct Kanal {
    proben: Vec<f32>,
    umrechner: Option<Umrechner>,
    fehler: Option<String>,
    beendet: bool,
    ersatz: Option<String>,
    /// Zeitanker der Mikrofon-Probe 0 (16-kHz-Zählung), gesetzt beim ersten
    /// Callback mit Daten.
    start: Option<Instant>,
}

/// Das Mikrofon des Mitschnitts — wie [`crate::aufnahme::Aufnahme`], aber ohne
/// Obergrenze (ein Gespräch darf länger als 20 Minuten dauern).
struct Mikrofon {
    geteilt: Arc<Mutex<Kanal>>,
    stopp: Sender<()>,
}

impl Mikrofon {
    fn starten(geraet: Option<&str>) -> Result<Mikrofon> {
        let geteilt = Arc::new(Mutex::new(Kanal {
            proben: Vec::with_capacity(TARGET_RATE as usize * 60),
            umrechner: None,
            fehler: None,
            beendet: false,
            ersatz: None,
            start: None,
        }));
        let (stopp, warten) = channel::<()>();
        let g = Arc::clone(&geteilt);
        let geraet = geraet.map(str::to_string);
        std::thread::Builder::new()
            .name("mitschnitt-mikro".into())
            .spawn(move || match oeffnen(geraet.as_deref(), &g) {
                Ok(strom) => {
                    let _ = warten.recv();
                    let _ = strom.pause();
                    drop(strom);
                }
                Err(f) => {
                    protokoll!("mitschnitt: {f:#}");
                    if let Ok(mut x) = g.lock() {
                        x.fehler = Some(format!("{f:#}"));
                    }
                }
            })
            .context("Mikrofon-Thread startet nicht")?;
        Ok(Mikrofon { geteilt, stopp })
    }

    fn fehler(&self) -> Option<String> {
        self.geteilt.lock().ok().and_then(|mut g| g.fehler.take())
    }

    fn ersatz(&self) -> Option<String> {
        self.geteilt.lock().ok().and_then(|mut g| g.ersatz.take())
    }

    /// Zeitanker der Mikrofon-Probe 0 (16-kHz-Zählung); `None`, solange noch
    /// kein Puffer eingetroffen ist.
    fn start(&self) -> Option<Instant> {
        self.geteilt.lock().ok().and_then(|g| g.start)
    }

    /// Holt die neuen Proben ab und leert den Puffer: ein stundenlanger
    /// Mitschnitt hält so nie mehr als das noch nicht Verarbeitete.
    fn abholen(&self) -> Vec<f32> {
        self.geteilt
            .lock()
            .map(|mut g| std::mem::take(&mut g.proben))
            .unwrap_or_default()
    }

    /// Beendet und gibt den noch nicht abgeholten Rest als 16 kHz mono zurück.
    fn beenden(self) -> Vec<f32> {
        let _ = self.stopp.send(());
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

fn name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|b| b.name().to_string())
}

fn suchen(name: &str) -> Option<cpal::Device> {
    crate::system::mikrofon_suchen(name)
}

/// Öffnet das gewählte Mikrofon (oder das Standardgerät) und hängt 16-kHz-Mono-
/// Proben an `geteilt` an. Läuft im Audio-Thread.
fn oeffnen(geraet: Option<&str>, geteilt: &Arc<Mutex<Kanal>>) -> Result<cpal::Stream> {
    let mut gewaehlt = geraet.and_then(suchen);
    if gewaehlt.is_none() {
        if let Some(gesucht) = geraet {
            let bis = std::time::Instant::now() + std::time::Duration::from_millis(2_000);
            while gewaehlt.is_none() && std::time::Instant::now() < bis {
                std::thread::sleep(std::time::Duration::from_millis(200));
                gewaehlt = suchen(gesucht);
            }
        }
    }
    let ersatz = gewaehlt.is_none() && geraet.is_some();
    let device = match gewaehlt {
        Some(d) => d,
        None => mikrofon_host().default_input_device().context(
            "Kein Mikrofon gefunden. Schließ eins an oder wähle ein anderes Eingabegerät.",
        )?,
    };
    let name = self::name(&device).unwrap_or_else(|| "Mikrofon".into());
    if ersatz {
        protokoll!("mitschnitt: {} fehlt, nehme {name}", geraet.unwrap_or(""));
        if let Ok(mut g) = geteilt.lock() {
            g.ersatz = Some(name.clone());
        }
    }
    let config = device
        .default_input_config()
        .context("Das Mikrofon meldet kein nutzbares Format.")?;
    let rate = config.sample_rate();
    let kanaele = config.channels() as usize;
    if let Ok(mut g) = geteilt.lock() {
        g.umrechner = Some(Umrechner::neu(rate, TARGET_RATE));
    }
    let sc: cpal::StreamConfig = config.into();
    let ziel = geteilt.clone();
    let bei_fehler = move |f: cpal::Error| {
        protokoll!("mitschnitt: Stromfehler {f}");
    };
    macro_rules! bauen {
        ($t:ty) => {{
            let ziel = ziel.clone();
            device
                .build_input_stream(
                    sc.clone(),
                    move |d: &[$t], _| anhaengen(d, &ziel, kanaele, rate),
                    bei_fehler,
                    None,
                )
                .map_err(|e| anyhow::anyhow!("Das Mikrofon ließ sich nicht öffnen ({e})."))
        }};
    }
    let strom = match config.sample_format() {
        cpal::SampleFormat::F32 => bauen!(f32),
        cpal::SampleFormat::I16 => bauen!(i16),
        cpal::SampleFormat::I32 => bauen!(i32),
        cpal::SampleFormat::U16 => bauen!(u16),
        cpal::SampleFormat::I8 => bauen!(i8),
        cpal::SampleFormat::U8 => bauen!(u8),
        f => anyhow::bail!("Das Audioformat des Mikrofons wird nicht unterstützt ({f:?})."),
    }?;
    strom
        .play()
        .map_err(|e| anyhow::anyhow!("Das Mikrofon ließ sich nicht starten ({e})."))?;
    protokoll!("mitschnitt: {name} mit {rate} Hz, {kanaele} Kanäle");
    Ok(strom)
}

fn anhaengen<T>(daten: &[T], geteilt: &Arc<Mutex<Kanal>>, kanaele: usize, rate: u32)
where
    T: Sample + SizedSample,
    f32: FromSample<T>,
{
    let mono: Vec<f32> = daten
        .chunks(kanaele.max(1))
        .map(|f| {
            let v = f.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / f.len() as f32;
            if v.is_finite() {
                v
            } else {
                0.0
            }
        })
        .collect();
    let Ok(mut g) = geteilt.lock() else { return };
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

/// Ein laufender Mitschnitt. Die beiden Audio-Threads (Mikrofon, Systemton)
/// sammeln unter Sperren; [`Mitschnitt::takt`] holt die neuen Proben ab,
/// rechnet das Echo heraus und schneidet fertige Abschnitte.
pub struct Mitschnitt {
    mikro: Option<Mikrofon>,
    system: Option<Systemton>,
    /// Nur wenn Mikrofon und Systemton laufen (Gespräch); beim Mithören
    /// gibt es nur eine Spur und nichts herauszurechnen.
    aec: Option<Echounterdruecker>,
    mikro_fertig: Vec<f32>,
    system_fertig: Vec<f32>,
    mikro_offen: usize,
    system_offen: usize,
    mikro_pos_ms: u64,
    system_pos_ms: u64,
    system_hinweis: Option<String>,
    start: Instant,
    /// Zuletzt kam hörbarer Systemton an (für die Anzeige).
    system_zuletzt_hoerbar: Option<Instant>,
    /// Lauteste Systemton-Probe des ganzen Gesprächs (dB, fürs Protokoll).
    system_spitze_db: f32,
    /// Pegel der zuletzt angekommenen Proben (0…1, für die Welle).
    pegel: f32,
    spuren: [f32; 2],
}

/// Die eine Quelle beim Mithören.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Einzelquelle {
    /// Ein Eingabegerät (`None` = Standard).
    Mikrofon(Option<String>),
    /// Der Systemton eines Ausgangs oder eines Programms.
    Systemton(SystemtonZiel),
}

/// Ab diesem Spitzenpegel gilt Systemton als hörbar (−50 dB: leise Stimme in
/// Teams liegt deutlich darüber, digitale Stille und Rauschen darunter).
const HOERBAR_DB: f32 = -50.0;

/// So lange leuchtet die Anzeige nach dem letzten hörbaren Ton nach.
const HOERBAR_NACH: Duration = Duration::from_millis(1_500);

impl Mitschnitt {
    /// Startet die gewünschten Spuren und kehrt sofort zurück. Das Mikrofon
    /// läuft unabhängig vom gewählten Ausgang oder Programm.
    pub fn starten(
        mikrofon: Option<&str>,
        mit_mikrofon: bool,
        ziel: Option<SystemtonZiel>,
    ) -> Result<Mitschnitt> {
        anyhow::ensure!(
            mit_mikrofon || ziel.is_some(),
            "Wähle mindestens eine Tonquelle."
        );
        let mikro = if mit_mikrofon {
            Some(Mikrofon::starten(mikrofon)?)
        } else {
            None
        };
        let system = ziel
            .map(Systemton::starten_mit)
            .transpose()
            .map_err(|f| anyhow::anyhow!(f))?;
        let aec = if mikro.is_some() && system.is_some() {
            Some(aec_bauen()?)
        } else {
            None
        };
        Ok(Self::aus(mikro, system, aec, None))
    }

    /// Startet genau eine Quelle (Mithören). Ein Systemton, der sich nicht
    /// öffnen lässt, meldet sich wie ein Mikrofon über [`Mitschnitt::mikro_fehler`]
    /// bzw. [`Mitschnitt::quelle_fehler`].
    pub fn einzeln(quelle: &Einzelquelle) -> Result<Mitschnitt> {
        match quelle {
            Einzelquelle::Mikrofon(geraet) => {
                let mikro = Mikrofon::starten(geraet.as_deref())?;
                Ok(Self::aus(Some(mikro), None, None, None))
            }
            Einzelquelle::Systemton(ziel) => {
                let system =
                    Systemton::starten_mit(ziel.clone()).map_err(|f| anyhow::anyhow!(f))?;
                Ok(Self::aus(None, Some(system), None, None))
            }
        }
    }

    fn aus(
        mikro: Option<Mikrofon>,
        system: Option<Systemton>,
        aec: Option<Echounterdruecker>,
        system_hinweis: Option<String>,
    ) -> Mitschnitt {
        Mitschnitt {
            mikro,
            system,
            aec,
            mikro_fertig: Vec::new(),
            system_fertig: Vec::new(),
            mikro_offen: 0,
            system_offen: 0,
            mikro_pos_ms: 0,
            system_pos_ms: 0,
            system_hinweis,
            start: Instant::now(),
            system_zuletzt_hoerbar: None,
            system_spitze_db: -120.0,
            pegel: 0.0,
            spuren: [0.; 2],
        }
    }

    /// Ließ sich die Quelle nicht öffnen? Beim Mithören gibt es nur eine:
    /// das Mikrofon oder den Systemton. Einmalig abholen.
    ///
    /// Nach [`Mitschnitt::takt`] aufrufen: der fängt einen ausgefallenen
    /// Systemton ab und merkt sich den Grund.
    pub fn quelle_fehler(&mut self) -> Option<String> {
        if let Some(f) = self.mikro_fehler() {
            return Some(f);
        }
        if self.mikro.is_none() && self.system.is_none() {
            return self.system_hinweis.take();
        }
        None
    }

    /// Getrennte Pegel für Mikrofon und Rechnerton, mit kurzem Nachlauf.
    pub fn spuren(&self) -> [f32; 2] {
        self.spuren
    }

    /// Pegel der zuletzt angekommenen Proben, 0…1 (wie beim Diktat).
    pub fn pegel(&self) -> f32 {
        self.pegel
    }

    /// Ließ sich das Mikrofon nicht öffnen? Einmalig abholen.
    pub fn mikro_fehler(&self) -> Option<String> {
        self.mikro.as_ref().and_then(|m| m.fehler())
    }

    /// Fehlte das gewählte Mikrofon, und mit welchem wird aufgenommen?
    pub fn mikro_ersatz(&self) -> Option<String> {
        self.mikro.as_ref().and_then(|m| m.ersatz())
    }

    /// Warum der Systemton fehlt (z. B. „Systemton auf dem Mac folgt“).
    pub fn system_hinweis(&self) -> Option<&str> {
        self.system_hinweis.as_deref()
    }

    /// Läuft gerade eine Systemton-Spur?
    pub fn systemton_laeuft(&self) -> bool {
        self.system.is_some()
    }

    /// Kam in den letzten Augenblicken hörbarer Systemton an? Zeigt im
    /// laufenden Gespräch, ob der Ton des Rechners überhaupt mitgeschnitten wird.
    pub fn systemton_hoerbar(&self) -> bool {
        self.system_zuletzt_hoerbar
            .is_some_and(|t| t.elapsed() <= HOERBAR_NACH)
    }

    pub fn systemton_warnung(&self) -> Option<&'static str> {
        tonfeder_domain::gespraech::signalwarnung(
            self.dauer_ms(),
            self.system.as_ref()?.start().is_some(),
            self.system_spitze_db > HOERBAR_DB,
        )
    }

    /// Lauteste Systemton-Probe bisher in dB (−120 = nie etwas).
    pub fn systemton_spitze_db(&self) -> f32 {
        self.system_spitze_db
    }

    /// Dauer seit Start in Millisekunden.
    pub fn dauer_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// Jedes Bild aufrufen: holt neue Proben, rechnet das Echo heraus und gibt
    /// alle inzwischen fertigen Abschnitte zurück.
    pub fn takt(&mut self) -> Vec<Segment> {
        let mut aus = Vec::new();
        // Systemton, der erst nach dem Start scheitert: ehrlich umstellen.
        let system_fehler = self.system.as_ref().and_then(|s| s.fehler());
        if let Some(f) = system_fehler {
            protokoll!("mitschnitt: Systemton ausgefallen: {f}");
            self.system_hinweis = Some(f);
            // Auch nach einem Gerätefehler gehören bereits gepufferte
            // Proben noch zur Aufnahme.
            let rest = self
                .system
                .take()
                .map(Systemton::beenden)
                .unwrap_or_default();
            self.system_fertig.extend_from_slice(&rest);
            // Ohne Referenz nichts mehr herausrechnen: was die AEC noch hält,
            // geht ans Mikrofon, danach läuft es unverändert durch.
            if let Some(mut aec) = self.aec.take() {
                let rest = aec.abschliessen(&rest);
                self.mikro_fertig.extend_from_slice(&rest);
            }
        }
        let mic_neu = self
            .mikro
            .as_ref()
            .map(Mikrofon::abholen)
            .unwrap_or_default();
        let sys_neu = self
            .system
            .as_ref()
            .map(Systemton::abholen)
            .unwrap_or_default();
        for (pegel, daten) in self.spuren.iter_mut().zip([&mic_neu, &sys_neu]) {
            *pegel = crate::aufnahme::pegel(daten).max(*pegel * 0.85);
        }
        let fuer_pegel = if self.mikro.is_some() {
            &mic_neu
        } else {
            &sys_neu
        };
        if !fuer_pegel.is_empty() {
            let n = fuer_pegel.len();
            self.pegel = crate::aufnahme::pegel(&fuer_pegel[n.saturating_sub(1280)..]);
        }
        if !sys_neu.is_empty() {
            let db = crate::system::spitze_db(&sys_neu);
            self.system_spitze_db = self.system_spitze_db.max(db);
            if db > HOERBAR_DB {
                self.system_zuletzt_hoerbar = Some(Instant::now());
            }
        }

        // Sobald beide Ströme einen Zeitanker haben, wird die Zuordnung
        // verankert (Referenz-Probe 0 gegen Mikrofon-Probe 0).
        let mic_t0 = self.mikro.as_ref().and_then(|m| m.start());
        let ref_t0 = self.system.as_ref().and_then(|s| s.start());
        if let (Some(aec), Some(mic_t0), Some(ref_t0)) = (self.aec.as_mut(), mic_t0, ref_t0) {
            aec.verankern(crate::aec::ref_minus_mic(mic_t0, ref_t0, TARGET_RATE));
        }

        if let Some(aec) = self.aec.as_mut() {
            // Echo herausrechnen: Mikrofon minus Systemton, beide Ströme in
            // Reihenfolge abgeglichen (siehe `Echounterdruecker::stroeme`).
            let bereinigt = aec.stroeme(&mic_neu, &sys_neu);
            self.mikro_fertig.extend_from_slice(&bereinigt);
        } else {
            self.mikro_fertig.extend_from_slice(&mic_neu);
        }
        if self.system.is_some() {
            self.system_fertig.extend_from_slice(&sys_neu);
        }

        schneiden(
            &mut self.mikro_fertig,
            &mut self.mikro_offen,
            &mut self.mikro_pos_ms,
            Spur::Mikro,
            &mut aus,
        );
        if !self.system_fertig.is_empty() {
            schneiden(
                &mut self.system_fertig,
                &mut self.system_offen,
                &mut self.system_pos_ms,
                Spur::System,
                &mut aus,
            );
        }
        aus
    }

    /// Beendet beide Spuren und schließt die offenen Reste als Abschnitte ab.
    pub fn beenden(mut self) -> Vec<Segment> {
        let mut aus = Vec::new();
        // Sobald beide Anker da sind, wird die Zuordnung verankert (falls
        // `takt` nie mit beiden Strömen lief).
        let mic_t0 = self.mikro.as_ref().and_then(|m| m.start());
        let ref_t0 = self.system.as_ref().and_then(|s| s.start());
        if let (Some(aec), Some(mic_t0), Some(ref_t0)) = (self.aec.as_mut(), mic_t0, ref_t0) {
            aec.verankern(crate::aec::ref_minus_mic(mic_t0, ref_t0, TARGET_RATE));
        }
        let sys_rest = match self.system.take() {
            Some(s) => {
                let rest = s.beenden();
                self.system_fertig.extend_from_slice(&rest);
                rest
            }
            None => Vec::new(),
        };
        let mic_rest = self.mikro.take().map(Mikrofon::beenden).unwrap_or_default();
        if let Some(aec) = self.aec.as_mut() {
            // Der letzte Mikrofon-Rest läuft noch durch die AEC: einspeisen,
            // dann mit der letzten Referenz alles Wartende durchschieben.
            let vor = aec.stroeme(&mic_rest, &[]);
            self.mikro_fertig.extend_from_slice(&vor);
            let nach = aec.abschliessen(&sys_rest);
            self.mikro_fertig.extend_from_slice(&nach);
        } else {
            self.mikro_fertig.extend_from_slice(&mic_rest);
        }
        rest_abschliessen(
            &self.mikro_fertig,
            self.mikro_offen,
            self.mikro_pos_ms,
            Spur::Mikro,
            &mut aus,
        );
        rest_abschliessen(
            &self.system_fertig,
            self.system_offen,
            self.system_pos_ms,
            Spur::System,
            &mut aus,
        );
        aus
    }
}

/// AEC3 allokiert viel: auf einem Thread mit großem Stack bauen.
fn aec_bauen() -> Result<Echounterdruecker> {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .name("aec-neu".into())
        .spawn(|| Echounterdruecker::neu(TARGET_RATE))
        .context("AEC-Thread startet nicht")?
        .join()
        .map_err(|_| anyhow::anyhow!("AEC-Thread brach ab"))
}

/// Kürzt den letzten Rest einer Spur auf die Sprache und hängt ihn als
/// Abschnitt an — ohne je per Index zu stürzen.
fn rest_abschliessen(
    puffer: &[f32],
    offen: usize,
    pos_ms: u64,
    spur: Spur,
    segmente: &mut Vec<Segment>,
) {
    const RATE: usize = TARGET_RATE as usize;
    let Some(rest) = puffer.get(offen..).filter(|r| !r.is_empty()) else {
        return;
    };
    let Some(s) = pausen::gespraech_trimmen(rest) else {
        return;
    };
    let Some(proben) = rest.get(s.von..s.bis).filter(|p| !p.is_empty()) else {
        return;
    };
    let basis = pos_ms + (offen * 1000 / RATE) as u64;
    segmente.push(Segment {
        spur,
        start_ms: basis + (s.von * 1000 / RATE) as u64,
        ende_ms: basis + (s.bis * 1000 / RATE) as u64,
        proben: proben.to_vec(),
    });
}

/// Schneidet am Pausenpunkt einen fertigen Abschnitt ab und räumt den Puffer.
/// Nutzt die Gesprächs-Regeln aus `domain::pausen::gespraech_schnitt`: erst an
/// einer Pause ≥ 700 ms (Satz-/Sprecherwechsel), nicht an jeder Atempause.
fn schneiden(
    puffer: &mut Vec<f32>,
    offen: &mut usize,
    pos_ms: &mut u64,
    spur: Spur,
    segmente: &mut Vec<Segment>,
) {
    const RATE: usize = TARGET_RATE as usize;
    // Erst ab einem halben Sekunde neuen Materials lohnt der Blick.
    if puffer.len() < *offen + RATE / 2 {
        return;
    }
    let Some(stueck) = puffer.get(*offen..) else {
        return;
    };
    if let Some(s) = pausen::gespraech_schnitt(stueck) {
        let bis = s.bis.min(stueck.len());
        // Ein leeres Stück (nur Geräusch) räumt nur, es wird nichts erkannt.
        if let Some(proben) = stueck.get(s.von..bis).filter(|p| !p.is_empty()) {
            let basis = *pos_ms + (*offen * 1000 / RATE) as u64;
            segmente.push(Segment {
                spur,
                start_ms: basis + (s.von * 1000 / RATE) as u64,
                ende_ms: basis + (bis * 1000 / RATE) as u64,
                proben: proben.to_vec(),
            });
        }
        let fertig = *offen + bis;
        puffer.drain(..fertig);
        *pos_ms += (fertig * 1000 / RATE) as u64;
        *offen = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 31 s leises Rauschen mit kurzen Geräuschen: hier lag beim Not-Schnitt
    /// `von` hinter `bis`, und `schneiden` stürzte im Hauptthread ab — die App
    /// beendete sich mitten im Gespräch.
    fn nur_geraeusche(seed: u32) -> Vec<f32> {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        let mut zahl = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        let rate = TARGET_RATE as usize;
        let mut p: Vec<f32> = (0..rate * 31).map(|_| zahl() * 0.001).collect();
        let mut t = rate;
        while t + rate * 3 / 10 < p.len() {
            for i in 0..rate * 3 / 10 {
                p[t + i] = zahl() * 0.3;
            }
            t += rate * 3 / 2 + (zahl().abs() * rate as f32) as usize;
        }
        p
    }

    #[test]
    fn ohne_quelle_startet_kein_gespraech() {
        assert!(Mitschnitt::starten(None, false, None).is_err());
    }

    #[test]
    fn schneiden_mit_nur_geraeuschen_stuerzt_nicht_und_raeumt() {
        for seed in 0..50 {
            let mut puffer = nur_geraeusche(seed);
            let vorher = puffer.len();
            let mut offen = 0;
            let mut pos_ms = 0;
            let mut segmente = Vec::new();
            schneiden(
                &mut puffer,
                &mut offen,
                &mut pos_ms,
                Spur::System,
                &mut segmente,
            );
            assert!(puffer.len() < vorher, "seed {seed}: nichts geräumt");
            assert!(segmente.iter().all(|s| !s.proben.is_empty()));
            assert!(segmente.iter().all(|s| s.start_ms <= s.ende_ms));
        }
    }

    #[test]
    fn rest_abschliessen_mit_offen_hinter_dem_ende_stuerzt_nicht() {
        let mut aus = Vec::new();
        rest_abschliessen(&[0.1; 100], 500, 0, Spur::Mikro, &mut aus);
        assert!(aus.is_empty());
    }
}

#[cfg(test)]
mod puffer_tests {
    use super::*;

    /// Der Aufnahmepuffer wird bei jedem Takt geleert, und trotzdem kommt
    /// jede Probe genau einmal an.
    #[test]
    fn takt_leert_den_puffer_ohne_etwas_zu_verlieren() {
        let geteilt = Arc::new(Mutex::new(Kanal {
            proben: Vec::new(),
            umrechner: None,
            fehler: None,
            beendet: false,
            ersatz: None,
            start: None,
        }));
        let (stopp, _warten) = channel::<()>();
        let mikro = Mikrofon {
            geteilt: Arc::clone(&geteilt),
            stopp,
        };
        let mut m = Mitschnitt::aus(Some(mikro), None, None, None);
        let ton: Vec<f32> = (0..TARGET_RATE as usize * 3)
            .map(|i| (i as f32 * 0.1).sin() * 0.5)
            .collect();
        let mut segmente = Vec::new();
        let stuecke: Vec<&[f32]> = ton.chunks(1600).collect();
        let (letztes, vorher) = stuecke.split_last().unwrap();
        for s in vorher {
            geteilt.lock().unwrap().proben.extend_from_slice(s);
            segmente.extend(m.takt());
            assert!(geteilt.lock().unwrap().proben.is_empty());
        }
        // Das letzte Stück holt erst `beenden` ab.
        geteilt.lock().unwrap().proben.extend_from_slice(letztes);
        segmente.extend(m.beenden());
        let proben: usize = segmente.iter().map(|s| s.proben.len()).sum();
        assert_eq!(proben, ton.len());
    }
}
