//! Manueller Gerätetest mit laufender Tonwiedergabe. Speichert kein Audio.
use std::time::{Duration, Instant};
use tonfeder_kern::mitschnitt::{Mitschnitt, Spur};
use tonfeder_kern::system::{ausgabegeraete, SystemtonZiel};

#[test]
#[ignore = "braucht eine aktive Wiedergabe bzw. virtuelle Testgeräte"]
fn gespraech_mit_systemton() {
    let name = std::env::var("TONFEDER_TEST_AUSGANG").ok();
    if let Some(n) = &name {
        assert!(
            ausgabegeraete().contains(n),
            "Ausgänge: {:?}",
            ausgabegeraete()
        );
    }
    let mikro = std::env::var("TONFEDER_TEST_MIKRO").ok();
    let mut m = Mitschnitt::starten(
        mikro.as_deref().filter(|n| !n.is_empty()),
        mikro.is_some(),
        Some(name.map_or(
            SystemtonZiel::Ausgang(None),
            SystemtonZiel::Gespraechsausgang,
        )),
    )
    .unwrap();
    let start = Instant::now();
    let mut segmente = Vec::new();
    while start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(33));
        segmente.extend(m.takt());
        assert_eq!(m.quelle_fehler(), None);
        assert_eq!(m.system_hinweis(), None);
    }
    let db = m.systemton_spitze_db();
    segmente.extend(m.beenden());
    for spur in [Spur::System, Spur::Mikro] {
        if spur == Spur::Mikro && mikro.is_none() {
            continue;
        }
        if std::env::var_os("TONFEDER_TEST_FREQUENZEN").is_some() {
            let hz = if spur == Spur::System { 331.0 } else { 713.0 };
            let staerke = |freq: f32| {
                segmente
                    .iter()
                    .filter(|s| s.spur == spur)
                    .flat_map(|s| s.proben.as_chunks::<1600>().0)
                    .map(|block| {
                        let mut re = 0.0;
                        let mut im = 0.0;
                        for (i, p) in block.iter().enumerate() {
                            let winkel = std::f32::consts::TAU * freq * i as f32 / 16000.;
                            re += p * winkel.cos();
                            im += p * winkel.sin();
                        }
                        re.hypot(im) / 1600.
                    })
                    .fold(0.0f32, f32::max)
            };
            eprintln!("{spur:?} 331 Hz={} 713 Hz={}", staerke(331.), staerke(713.));
            assert!(
                staerke(hz) > 0.001 && staerke(hz) > staerke(1044. - hz) * 2.,
                "Falscher Ton auf {spur:?}"
            );
        }
        assert!(
            segmente
                .iter()
                .any(|s| s.spur == spur && s.proben.len() > 8000 && s.ende_ms > s.start_ms),
            "Keine nutzbare Spur {spur:?}, Systemton {db} dB"
        );
    }
}
