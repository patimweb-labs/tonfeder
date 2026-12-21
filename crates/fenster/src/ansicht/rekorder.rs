//! Aufnahmebereich: Knopf, Uhr, Welle, Chips.

use tonfeder_domain::katalog::SPRACHEN;
use tonfeder_oberflaeche::bausteine::{self, aufnahmeknopf, chip, taste, welle, Wellenart};
use tonfeder_oberflaeche::egui::{self, pos2, vec2, Sense, Stroke, Ui};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, Farben};

use crate::aktion::Aktion;
use crate::ansicht::wahl;
use crate::modell::{Bildschirm, Modell, Offen, Plattform};

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let breite = ui.available_width();
    // Oben 28, Inhalt (Uhr 48, Welle 8+54, Chips 12+30) 152, unten 24.
    let kurz = ui.available_height() < thema::SIZE_CHRONIK;
    let hoehe = if kurz {
        thema::SIZE_AUFNAHMEKNOPF + thema::SPACE_5 * 2.
    } else {
        28.0 + 152.0 + 24.0
    };
    let (rect, _) = ui.allocate_exact_size(vec2(breite, hoehe), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );
    let schmal = breite < thema::SIZE_KOMPAKT || kurz;
    let innen = rect.shrink2(vec2(if schmal { thema::SPACE_5 } else { 36.0 }, 0.0));
    let bild = m.bildschirm();
    let aufnahme = bild == Bildschirm::Aufnahme;

    // Knopf links, senkrecht mittig.
    let knopf = egui::Rect::from_center_size(
        pos2(
            innen.left() + thema::SIZE_AUFNAHMEKNOPF / 2.0,
            if kurz {
                rect.center().y
            } else {
                rect.top() + 28.0 + 76.0
            },
        ),
        vec2(thema::SIZE_AUFNAHMEKNOPF, thema::SIZE_AUFNAHMEKNOPF),
    );
    let mut ku = ui.new_child(egui::UiBuilder::new().max_rect(knopf));
    let aktiv = m.bereit() && !m.erkennt && !m.ptt_gehalten;
    let pegel = m.pegel.back().copied().unwrap_or(0.0);
    if aufnahmeknopf(&mut ku, f, aufnahme, aktiv, pegel, m.zeit).clicked() {
        a.push(Aktion::AufnahmeUmschalten);
    }

    if schmal {
        let rechts = egui::Rect::from_min_max(
            pos2(knopf.right() + thema::SPACE_5, knopf.top()),
            pos2(innen.right(), knopf.bottom()),
        );
        let mut r = ui.new_child(egui::UiBuilder::new().max_rect(rechts));
        r.label(
            egui::RichText::new(m.uhr())
                .font(schrift(thema::FONT_SIZE_HELD))
                .color(f.text_default),
        );
        r.label(match bild {
            Bildschirm::Aufnahme => "Aufnahme läuft",
            Bildschirm::Erkennt => "Erkennung läuft",
            Bildschirm::Fertig => "Fertig",
            _ => "Bereit zum Diktieren",
        });
        if kurz {
            return;
        }
        let chips = egui::Rect::from_min_max(
            pos2(innen.left(), knopf.bottom() + thema::SPACE_3),
            innen.max,
        );
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(chips));
        u.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = thema::SPACE_2;
            if breite >= thema::SIZE_CHRONIK {
                sprachchip(ui, m, f, a);
            }
            mikrofonchip(ui, m, f, a);
        });
        return;
    }
    // Rechts: Uhr und Zustand, Welle, Chips.
    let rechts = egui::Rect::from_min_max(
        pos2(knopf.right() + 28.0, rect.top() + 28.0),
        pos2(innen.right(), rect.bottom() - 24.0),
    );
    let mut r = ui.new_child(egui::UiBuilder::new().max_rect(rechts));
    r.spacing_mut().item_spacing = vec2(0.0, 0.0);
    r.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 0.0);
        let uhr = egui::RichText::new(m.uhr())
            .font(thema::schrift(thema::FONT_SIZE_UHR))
            .color(if aufnahme {
                f.text_default
            } else {
                f.text_faint
            });
        ui.label(uhr);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            ui.add_space(0.0);
            if aufnahme {
                let (p, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                bausteine::punkt(ui, p.center() + vec2(0.0, 6.0), 8.0, f.akzent_normal, false);
            }
            let text = match bild {
                Bildschirm::Aufnahme if m.ptt_gehalten => "Hört zu – loslassen zum Einfügen",
                Bildschirm::Aufnahme => "Aufnahme läuft",
                Bildschirm::Erkennt => "Wird transkribiert",
                Bildschirm::Fertig => "Fertig",
                Bildschirm::Vorbereiten => "Modell wird vorbereitet",
                Bildschirm::KeinModell => "Kein Modell geladen",
                Bildschirm::Bereit => "Bereit zum Diktieren",
            };
            ui.add_space(0.0);
            ui.vertical(|ui| {
                ui.add_space(15.0);
                ui.label(
                    egui::RichText::new(text)
                        .font(schrift(thema::FONT_SIZE_MD))
                        .color(f.text_muted),
                );
            });
        });
    });
    r.add_space(8.0);
    let art = match bild {
        Bildschirm::Aufnahme => Wellenart::Aufnahme,
        Bildschirm::Fertig | Bildschirm::Erkennt => Wellenart::Gedaempft,
        _ => Wellenart::Ruhe,
    };
    let pegel: Vec<f32> = m.pegel.iter().copied().collect();
    welle(&mut r, f, &pegel, art);
    r.add_space(12.0);
    r.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
        sprachchip(ui, m, f, a);
        mikrofonchip(ui, m, f, a);
        if ui.available_width() > 240.0 {
            tastenhinweis(ui, m, f);
        }
    });
}

fn de_zahl(x: f32) -> String {
    format!("{x:.1}").replace('.', ",")
}

fn sprachchip(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let s = m.sprache();
    let r = chip(
        ui,
        f,
        Icon::Globus,
        s.name,
        None,
        false,
        true,
    )
    .on_hover_text("Das Modell erkennt die Sprache selbst. Hier siehst du, wie genau es in deiner Sprache ist.");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::Sprache {
            Offen::Nichts
        } else {
            Offen::Sprache
        }));
    }
    if m.offen == Offen::Sprache {
        let offen = bausteine::popover(ui.ctx(), f, "sprache", r.rect, false, 270.0, |ui| {
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    let eintraege: Vec<_> = SPRACHEN
                        .iter()
                        .map(|x| {
                            (
                                x.name.to_string(),
                                Some(format!("{} %", de_zahl(x.wer))),
                                x.id == s.id,
                            )
                        })
                        .collect();
                    if let Some(i) = wahl::liste(ui, f, "DEINE SPRACHE", &eintraege, true) {
                        a.push(Aktion::Sprache(SPRACHEN[i].id.into()));
                        a.push(Aktion::Schliessen);
                    }
                });
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new("Erkannt wird automatisch — die Auswahl zeigt nur die Fehlerrate (WER) für deine Sprache.").font(schrift(11.0)).color(f.text_faint)).wrap());
        });
        if !offen {
            a.push(Aktion::Schliessen);
        }
    }
}

fn mikrofonchip(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let name = m
        .mikrofon()
        .map(kuerzen)
        .unwrap_or_else(|| "Kein Mikrofon".into());
    let r = chip(
        ui,
        f,
        Icon::Mikrofon,
        &name,
        None,
        m.mikrofon().is_none(),
        true,
    )
    .on_hover_text("Mikrofon wählen");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::Mikrofon {
            Offen::Nichts
        } else {
            Offen::Mikrofon
        }));
    }
    if m.offen == Offen::Mikrofon {
        let offen = bausteine::popover(ui.ctx(), f, "mikrofon", r.rect, false, 300.0, |ui| {
            if m.geraete.is_empty() {
                bausteine::ueberschrift(ui, f, "MIKROFON");
                ui.label(
                    egui::RichText::new("Kein Eingabegerät gefunden")
                        .font(schrift(12.0))
                        .color(f.text_faint),
                );
                return;
            }
            let aktuell = m.mikrofon();
            let eintraege: Vec<_> = m
                .geraete
                .iter()
                .map(|g| (g.clone(), None, Some(g.as_str()) == aktuell))
                .collect();
            if let Some(i) = wahl::liste(ui, f, "MIKROFON", &eintraege, !m.beschaeftigt()) {
                a.push(Aktion::Mikrofon(Some(m.geraete[i].clone())));
                a.push(Aktion::Schliessen);
            }
        });
        if !offen {
            a.push(Aktion::Schliessen);
        }
    }
}

/// Lange Gerätenamen in der Mitte kürzen.
fn kuerzen(name: &str) -> String {
    let z: Vec<char> = name.chars().collect();
    if z.len() <= 26 {
        return name.to_string();
    }
    let vorn: String = z[..14].iter().collect();
    let hinten: String = z[z.len() - 10..].iter().collect();
    format!("{vorn}…{hinten}")
}

fn tastenhinweis(ui: &mut Ui, m: &Modell, f: &Farben) {
    ui.spacing_mut().item_spacing = vec2(5.0, 0.0);
    let kuerzel = if m.plattform == Plattform::Mac {
        "⌘R"
    } else {
        "Strg+R"
    };
    taste(ui, f, "Leertaste");
    ui.label(
        egui::RichText::new("oder")
            .font(schrift(12.0))
            .color(f.text_faint),
    );
    taste(ui, f, kuerzel);
    if m.einstellungen.ptt_an && m.ptt_freigabe && m.plattform.waehlt_taste() {
        ui.label(
            egui::RichText::new("· überall:")
                .font(schrift(12.0))
                .color(f.text_faint),
        );
        taste(
            ui,
            f,
            &m.einstellungen.ptt_taste.kurz_fuer(m.plattform.kennung()),
        );
    }
}
