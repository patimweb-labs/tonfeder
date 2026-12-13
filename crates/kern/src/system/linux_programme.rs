//! Linux: den Ton einzelner Programme hören, über PipeWire. Jedes Programm,
//! das abspielt, hat einen oder mehrere Ströme („Stream/Output/Audio“, z. B.
//! ein Strom je Browser-Tab). Für jeden davon öffnet Tonfeder einen eigenen
//! Aufnahmestrom mit `target.object` = Seriennummer des Stroms; PipeWire
//! verbindet ihn direkt mit dem Programm, ohne dessen Wiedergabe umzuleiten.
//! Die Ströme kommen schon als 16 kHz mono (PipeWire wandelt), der
//! [`super::Mischer`] legt sie über ihre Zeitanker zusammen.
//!
//! cpal kann das nicht: es führt Programm-Ströme nur als Ausgabe. Das
//! `pipewire`-Crate ist dasselbe, das cpal ohnehin mitbringt.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::spa;
use tonfeder_domain::mithoeren::Programm;

use super::{LeseFaden, Mischer, SystemtonPuffer, SystemtonStrom, TARGET_RATE};

const STROM_AUSGABE: &str = "Stream/Output/Audio";

/// Ein Wiedergabe-Strom eines Programms.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AppStrom {
    serial: String,
    programm: String,
}

/// Die eigenen Ströme (Hinweisklang) gehören nicht in die Liste.
fn ist_eigen(programm: &str) -> bool {
    programm.eq_ignore_ascii_case("tonfeder")
}

/// Aus allen Strömen die Programme, je Programm einmal.
fn programme_aus(stroeme: &[AppStrom]) -> Vec<Programm> {
    let mut aus: Vec<Programm> = Vec::new();
    for s in stroeme.iter().filter(|s| !ist_eigen(&s.programm)) {
        if !aus.iter().any(|p| p.kennung == s.programm) {
            aus.push(Programm {
                kennung: s.programm.clone(),
                name: s.programm.clone(),
            });
        }
    }
    aus
}

/// Die Seriennummern aller Ströme eines Programms.
fn ziele_fuer(stroeme: &[AppStrom], kennung: &str) -> Vec<String> {
    stroeme
        .iter()
        .filter(|s| s.programm == kennung)
        .map(|s| s.serial.clone())
        .collect()
}

fn pw_fehler(e: impl std::fmt::Display) -> String {
    format!("PipeWire antwortet nicht ({e}).")
}

/// Fragt PipeWire nach allen Wiedergabe-Strömen (ein Rundlauf).
fn stroeme_lesen() -> Result<Vec<AppStrom>, String> {
    pw::init();
    let hauptschleife = pw::main_loop::MainLoopRc::new(None).map_err(pw_fehler)?;
    let kontext = pw::context::ContextRc::new(&hauptschleife, None).map_err(pw_fehler)?;
    let kern = kontext.connect_rc(None).map_err(pw_fehler)?;
    let register = kern.get_registry_rc().map_err(pw_fehler)?;
    let gefunden: Rc<RefCell<Vec<AppStrom>>> = Rc::default();
    let g = Rc::clone(&gefunden);
    let _register_hoerer = register
        .add_listener_local()
        .global(move |obj| {
            if obj.type_ != pw::types::ObjectType::Node {
                return;
            }
            let Some(p) = obj.props else { return };
            if p.get("media.class") != Some(STROM_AUSGABE) {
                return;
            }
            let programm = p.get("application.name").or_else(|| p.get("node.name"));
            if let (Some(serial), Some(programm)) = (p.get("object.serial"), programm) {
                g.borrow_mut().push(AppStrom {
                    serial: serial.to_string(),
                    programm: programm.to_string(),
                });
            }
        })
        .register();
    let fertig = Rc::new(Cell::new(false));
    let warten = kern.sync(0).map_err(pw_fehler)?;
    let f = Rc::clone(&fertig);
    let _kern_hoerer = kern
        .add_listener_local()
        .done(move |id, seq| {
            if id == pw::core::PW_ID_CORE && seq == warten {
                f.set(true);
            }
        })
        .register();
    let bis = Instant::now() + Duration::from_secs(2);
    while !fertig.get() && Instant::now() < bis {
        hauptschleife
            .loop_()
            .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(50)));
    }
    let liste = gefunden.borrow().clone();
    Ok(liste)
}

/// Programme, die gerade einen Wiedergabe-Strom haben.
pub(crate) fn programme() -> Vec<Programm> {
    match stroeme_lesen() {
        Ok(s) => programme_aus(&s),
        Err(f) => {
            crate::protokoll!("programme: {f}");
            Vec::new()
        }
    }
}

/// Hört allen Strömen des Programms `kennung` zu.
pub(crate) fn programm_oeffnen(
    geteilt: &Arc<Mutex<SystemtonPuffer>>,
    kennung: &str,
) -> Result<SystemtonStrom, String> {
    let ziele = ziele_fuer(&stroeme_lesen()?, kennung);
    if ziele.is_empty() {
        return Err(format!(
            "{kennung} spielt gerade nichts ab. Starte die Wiedergabe und versuch es noch einmal."
        ));
    }
    crate::protokoll!("programm: {kennung}, {} Ströme", ziele.len());
    let g = Arc::clone(geteilt);
    let faden = LeseFaden::starten("programm-lesen", move |stopp, bereit| {
        if let Err(f) = lesen(&ziele, &g, &stopp, &bereit) {
            let _ = bereit.send(Err(f));
        }
    })?;
    Ok(SystemtonStrom::Faden(faden))
}

/// Was ein Aufnahmestrom seit dem letzten Abholen gesammelt hat.
#[derive(Default)]
struct Eingang {
    start: Option<Instant>,
    proben: Vec<f32>,
}

/// Das gewünschte Format: 32-Bit-Gleitkomma, 16 kHz, mono — PipeWire wandelt.
fn format_param() -> Result<Vec<u8>, String> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(TARGET_RATE);
    info.set_channels(1);
    let obj = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(obj),
    )
    .map(|(c, _)| c.into_inner())
    .map_err(|e| format!("Audioformat nicht beschreibbar ({e:?})"))
}

/// Läuft im Lesefaden: verbindet je Ziel einen Aufnahmestrom, meldet
/// `bereit` und mischt, bis `stopp` gesetzt ist.
fn lesen(
    ziele: &[String],
    geteilt: &Arc<Mutex<SystemtonPuffer>>,
    stopp: &AtomicBool,
    bereit: &Sender<Result<(), String>>,
) -> Result<(), String> {
    pw::init();
    let hauptschleife = pw::main_loop::MainLoopRc::new(None).map_err(pw_fehler)?;
    let kontext = pw::context::ContextRc::new(&hauptschleife, None).map_err(pw_fehler)?;
    let kern = kontext.connect_rc(None).map_err(pw_fehler)?;
    let format = format_param()?;

    let eingaenge: Vec<Rc<RefCell<Eingang>>> = ziele.iter().map(|_| Rc::default()).collect();
    let mut stroeme = Vec::new();
    let mut hoerer = Vec::new();
    for (ziel, eingang) in ziele.iter().zip(&eingaenge) {
        let mut props = pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Accessibility",
            *pw::keys::APP_NAME => "Tonfeder",
            *pw::keys::NODE_NAME => "tonfeder-mithoeren",
        };
        props.insert(*pw::keys::TARGET_OBJECT, ziel.as_str());
        // Verschwindet das Programm, nicht stattdessen das Mikrofon nehmen.
        props.insert("node.dont-reconnect", "true");
        props.insert("node.dont-fallback", "true");
        let strom =
            pw::stream::StreamBox::new(&kern, "tonfeder-mithoeren", props).map_err(pw_fehler)?;
        let e = Rc::clone(eingang);
        let h = strom
            .add_local_listener_with_user_data(())
            .process(move |s, _| {
                let Some(mut puffer) = s.dequeue_buffer() else {
                    return;
                };
                let Some(daten) = puffer.datas_mut().first_mut() else {
                    return;
                };
                let groesse = daten.chunk().size() as usize;
                let Some(bytes) = daten.data() else { return };
                let bytes = bytes.get(..groesse.min(bytes.len())).unwrap_or(&[]);
                let neu: Vec<f32> = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .map(|v| if v.is_finite() { v } else { 0.0 })
                    .collect();
                let mut e = e.borrow_mut();
                if e.start.is_none() && !neu.is_empty() {
                    let zurueck = neu.len() as f64 / f64::from(TARGET_RATE);
                    e.start = Some(Instant::now() - Duration::from_secs_f64(zurueck));
                }
                e.proben.extend(neu);
            })
            .register()
            .map_err(pw_fehler)?;
        let mut params =
            [spa::pod::Pod::from_bytes(&format)
                .ok_or_else(|| "Audioformat ungültig".to_string())?];
        strom
            .connect(
                spa::utils::Direction::Input,
                None,
                pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .map_err(pw_fehler)?;
        stroeme.push(strom);
        hoerer.push(h);
    }
    let _ = bereit.send(Ok(()));

    let mut mischer = Mischer::neu(eingaenge.len(), TARGET_RATE);
    loop {
        let ende = stopp.load(Ordering::SeqCst);
        if !ende {
            hauptschleife
                .loop_()
                .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(20)));
        }
        for (i, e) in eingaenge.iter().enumerate() {
            let mut e = e.borrow_mut();
            let neu = std::mem::take(&mut e.proben);
            if let (Some(start), false) = (e.start, neu.is_empty()) {
                mischer.zufuegen(i, start, &neu);
            }
        }
        let gemischt = if ende {
            mischer.abschliessen()
        } else {
            mischer.mischen()
        };
        if let Ok(mut g) = geteilt.lock() {
            if g.start.is_none() {
                g.start = mischer.start();
            }
            g.proben.extend(gemischt);
        }
        if ende {
            break;
        }
    }
    for s in &stroeme {
        let _ = s.disconnect();
    }
    drop(hoerer);
    drop(stroeme);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gegen ein echtes PipeWire: `TONFEDER_PROGRAMM=<application.name>`
    /// muss gerade etwas abspielen; der Test hört 1,5 s nur diesem Programm zu.
    #[test]
    #[ignore]
    fn echtes_programm() {
        let Some(kennung) = std::env::var_os("TONFEDER_PROGRAMM") else {
            return;
        };
        let kennung = kennung.to_string_lossy().to_string();
        let liste = programme();
        assert!(
            liste.iter().any(|p| p.kennung == kennung),
            "{kennung} fehlt in {liste:?}"
        );
        let s =
            crate::system::Systemton::starten_mit(crate::system::SystemtonZiel::Programm(kennung))
                .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let proben = s.beenden();
        let spitze = proben.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        eprintln!("{} Proben, Spitze {spitze:.3}", proben.len());
        assert!(proben.len() > 16_000, "zu wenig Proben: {}", proben.len());
        assert!(spitze > 0.05, "nur Stille");
    }

    fn strom(serial: &str, programm: &str) -> AppStrom {
        AppStrom {
            serial: serial.into(),
            programm: programm.into(),
        }
    }

    #[test]
    fn programme_je_einmal_ohne_tonfeder() {
        let s = [
            strom("10", "Firefox"),
            strom("11", "Firefox"),
            strom("12", "Tonfeder"),
            strom("13", "Spotify"),
        ];
        let namen: Vec<_> = programme_aus(&s).into_iter().map(|p| p.name).collect();
        assert_eq!(namen, ["Firefox", "Spotify"]);
    }

    #[test]
    fn alle_stroeme_eines_programms_sind_ziele() {
        let s = [
            strom("10", "Firefox"),
            strom("13", "Spotify"),
            strom("11", "Firefox"),
        ];
        assert_eq!(ziele_fuer(&s, "Firefox"), ["10", "11"]);
        assert!(ziele_fuer(&s, "VLC").is_empty());
    }

    #[test]
    fn format_ist_beschreibbar() {
        let f = format_param().unwrap();
        assert!(spa::pod::Pod::from_bytes(&f).is_some());
    }
}
