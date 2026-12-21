//! Rendert alle Szenen als PNG nach `target/vorschau/` (zum Vergleich mit
//! der Swift-Fassung) und prüft nebenbei, dass jede Szene ohne Panik zeichnet.
//! `cargo test -p tonfeder-fenster --test vorschau -- --nocapture`

use tonfeder_domain::katalog::Motor;
use tonfeder_fenster::modell::Plattform;
use tonfeder_fenster::{ansicht, vorschau};
use tonfeder_oberflaeche::thema::{self, Thema};

fn rendern(plattform: Plattform, motor: Motor, ordner: &str, ppp: f32) {
    let ziel = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/vorschau")
        .join(ordner);
    std::fs::create_dir_all(&ziel).unwrap();
    for (name, modell, dunkel) in vorschau::szenen(plattform, motor) {
        if matches!(ordner, "tablet" | "mini" | "quer")
            && ![
                "01", "02", "03", "05", "15", "16", "21", "23", "24", "27", "31", "32", "38", "43",
                "44", "45",
            ]
            .iter()
            .any(|k| name.starts_with(k))
        {
            continue;
        }
        let thema = if dunkel { Thema::Dunkel } else { Thema::Hell };
        let mut eingerichtet = false;
        // Auch die klassische Desktop-Mindestgröße bleibt im Vergleich.
        let groesse = if ordner == "telefon" {
            tonfeder_oberflaeche::egui::vec2(390., 844.)
        } else if ordner == "quer" {
            tonfeder_oberflaeche::egui::vec2(844., 390.)
        } else if ordner == "tablet" {
            tonfeder_oberflaeche::egui::vec2(768., 1024.)
        } else if ordner == "mini" {
            tonfeder_oberflaeche::egui::vec2(thema::SIZE_MINIMUM, thema::SIZE_MIN_HOEHE)
        } else if name.ends_with("-schmal") {
            tonfeder_oberflaeche::egui::vec2(960.0, 620.0)
        } else {
            tonfeder_oberflaeche::egui::vec2(1080.0, 700.0)
        };
        let mut h = egui_kittest::Harness::builder()
            .with_size(groesse)
            .with_pixels_per_point(ppp)
            .build_ui(move |ui| {
                if !eingerichtet {
                    tonfeder_oberflaeche::einrichten(ui.ctx());
                    eingerichtet = true;
                }
                thema::anwenden(ui.ctx(), thema);
                let _ = ansicht::zeichnen(ui, &modell, thema.farben());
            });
        h.run_steps(4);
        let bild = h.render().expect("rendern");
        bild.save(ziel.join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn vorschau_mac() {
    rendern(Plattform::Mac, Motor::Phonon, "mac", 2.0);
    rendern(Plattform::Mac, Motor::Phonon, "mac-1x", 1.0);
}

#[test]
fn vorschau_linux() {
    rendern(Plattform::Linux, Motor::Onnx, "linux", 2.0);
}

#[test]
fn vorschau_windows() {
    rendern(Plattform::Windows, Motor::Onnx, "windows", 2.0);
}

#[test]
fn kompakt() {
    for ordner in ["telefon", "mini", "tablet", "quer"] {
        rendern(Plattform::Mac, Motor::Phonon, ordner, 1.);
    }
}

#[test]
fn aktionen_im_sichtbereich() {
    use egui_kittest::kittest::Queryable;
    use tonfeder_oberflaeche::egui;
    for (w, h) in [
        (320., 480.),
        (390., 844.),
        (768., 1024.),
        (844., 390.),
        (640., 620.),
        (960., 620.),
    ] {
        for (plattform, motor) in [
            (Plattform::Mac, Motor::Phonon),
            (Plattform::Windows, Motor::Onnx),
            (Plattform::Linux, Motor::Onnx),
        ] {
            if h < thema::SIZE_MIN_HOEHE && plattform != Plattform::Mac {
                continue;
            }
            for (name, modell, _) in vorschau::szenen(plattform, motor) {
                let mut labels = match &name[..2] {
                    "01" => vec!["Kopieren"],
                    "23" | "44" => vec!["Pause", "Beenden", "Kopieren"],
                    "43" => vec!["Fortsetzen", "Beenden", "Kopieren"],
                    _ => continue,
                };
                labels.push(if w < thema::SIZE_KOMPAKT {
                    "Export"
                } else {
                    "Exportieren …"
                });
                let mut init = false;
                let mut test = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(w, h))
                    .build_ui(move |ui| {
                        if !init {
                            tonfeder_oberflaeche::einrichten(ui.ctx());
                            init = true;
                        }
                        thema::anwenden(ui.ctx(), Thema::Hell);
                        let _ = ansicht::zeichnen(ui, &modell, Thema::Hell.farben());
                    });
                test.run_steps(4);
                let unten = test
                    .query_by_label("Mitschrift")
                    .map_or(h, |n| n.rect().top());
                for label in labels {
                    let r = test.get_by_label(label).rect();
                    assert!(
                        r.left() >= 0. && r.right() <= w && r.top() >= 0. && r.bottom() <= unten,
                        "{name} {w}x{h} {label} {r:?} bis {unten}"
                    );
                }
            }
        }
    }
}
