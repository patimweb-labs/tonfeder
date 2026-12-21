//! Der Bereich „Mithören“: oben das Aufnahmeband mit der Quelle, darunter
//! die fortlaufende Mitschrift. Gestartet und pausiert wird nur mit dem
//! großen Knopf — Tasten bleiben beim Diktat. Reine Darstellung.

use tonfeder_domain::mithoeren::{mm_ss, Art, Programm, Quelle};
use tonfeder_oberflaeche::bausteine::{
    self, aufnahmeknopf, chip, knopf, welle, Knopfart, Wellenart,
};
use tonfeder_oberflaeche::egui::{
    self, pos2, vec2, Align, Layout, Margin, Rect, Sense, Stroke, Ui,
};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben};

use crate::aktion::Aktion;
use crate::ansicht::wahl;
use crate::modell::{Modell, MotorStatus, Offen};

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    band(ui, m, f, a);
    dokument(ui, m, f, a);
}

/// Symbol einer Quellenart.
pub fn icon(art: Art) -> Icon {
    match art {
        Art::Eingang => Icon::Mikrofon,
        Art::Ausgang => Icon::Lautsprecher,
        Art::Programm => Icon::Programm,
    }
}

/// Was neben der Uhr steht.
fn zustand(m: &Modell) -> &'static str {
    let h = &m.mithoeren;
    if h.laeuft {
        "Hört zu"
    } else if m.bildschirm_aufnahme
        || matches!(m.gespraech, crate::modell::GespraechZustand::Laeuft(_))
    {
        "Gerade läuft eine andere Aufnahme"
    } else if !m.bereit() {
        match m.status {
            MotorStatus::Startet { .. } | MotorStatus::Pruefen => "Modell wird vorbereitet",
            _ => "Kein Modell geladen",
        }
    } else if !h.mitschrift.ist_leer() {
        "Pausiert – der Knopf schreibt weiter"
    } else {
        "Bereit zum Mithören"
    }
}

fn band(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    if ui.available_width() < thema::SIZE_KOMPAKT {
        egui::Frame::new()
            .inner_margin(Margin::same(thema::SPACE_3 as i8))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::splat(thema::SPACE_2);
                ui.horizontal_wrapped(|ui| {
                    let name = if m.mithoeren.laeuft {
                        "Pausieren"
                    } else {
                        "Fortsetzen"
                    };
                    if knopf(
                        ui,
                        f,
                        Knopfart::Haupt,
                        None,
                        name,
                        m.mithoeren.laeuft || m.mithoeren_startbar(),
                    )
                    .clicked()
                    {
                        a.push(Aktion::MithoerenUmschalten);
                    }
                    ui.label(m.mithoeren_uhr());
                });
                quellenchip(ui, m, f, a);
            });
        return;
    }
    let breite = ui.available_width();
    // Wie das Diktat: oben 28, Inhalt 152, unten 24.
    let hoehe = 28.0 + 152.0 + 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(breite, hoehe), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );
    let innen = rect.shrink2(vec2(36.0, 0.0));
    let laeuft = m.mithoeren.laeuft;

    let knopf_rect = Rect::from_center_size(
        pos2(
            innen.left() + thema::SIZE_AUFNAHMEKNOPF / 2.0,
            rect.top() + 28.0 + 76.0,
        ),
        vec2(thema::SIZE_AUFNAHMEKNOPF, thema::SIZE_AUFNAHMEKNOPF),
    );
    let mut ku = ui.new_child(egui::UiBuilder::new().max_rect(knopf_rect));
    let aktiv = laeuft || m.mithoeren_startbar();
    let pegel = m.pegel.back().copied().unwrap_or(0.0);
    let name = if laeuft {
        "Mithören pausieren"
    } else {
        "Mithören starten"
    };
    let r = aufnahmeknopf(&mut ku, f, laeuft, aktiv, pegel, m.zeit);
    if bausteine::klickbar(r, aktiv, name).clicked() {
        a.push(Aktion::MithoerenUmschalten);
    }

    let rechts = Rect::from_min_max(
        pos2(knopf_rect.right() + 28.0, rect.top() + 28.0),
        pos2(innen.right(), rect.bottom() - 24.0),
    );
    let mut r = ui.new_child(egui::UiBuilder::new().max_rect(rechts));
    r.spacing_mut().item_spacing = vec2(0.0, 0.0);
    r.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 0.0);
        ui.label(
            egui::RichText::new(m.mithoeren_uhr())
                .font(schrift(thema::FONT_SIZE_UHR))
                .color(if laeuft { f.text_default } else { f.text_faint }),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            if laeuft {
                let (p, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                bausteine::punkt(ui, p.center() + vec2(0.0, 6.0), 8.0, f.akzent_normal, false);
            }
            ui.vertical(|ui| {
                ui.add_space(15.0);
                ui.label(
                    egui::RichText::new(zustand(m))
                        .font(schrift(thema::FONT_SIZE_MD))
                        .color(f.text_muted),
                );
            });
        });
    });
    r.add_space(8.0);
    let art = if laeuft {
        Wellenart::Aufnahme
    } else if m.mithoeren.mitschrift.ist_leer() {
        Wellenart::Ruhe
    } else {
        Wellenart::Gedaempft
    };
    let werte: Vec<f32> = m.pegel.iter().copied().collect();
    welle(&mut r, f, &werte, art);
    r.add_space(12.0);
    r.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
        quellenchip(ui, m, f, a);
        if ui.available_width() > 220.0 {
            ui.label(
                egui::RichText::new("Nur per Klick – Tasten bleiben beim Diktat")
                    .font(schrift(12.0))
                    .color(f.text_faint),
            );
        }
    });
}

fn kuerzen(name: &str) -> String {
    let z: Vec<char> = name.chars().collect();
    if z.len() <= 34 {
        return name.to_string();
    }
    let vorn: String = z[..18].iter().collect();
    let hinten: String = z[z.len() - 13..].iter().collect();
    format!("{vorn}…{hinten}")
}

/// Die Quelle als Chip; ein Klick öffnet die Auswahl.
fn quellenchip(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let q = &m.einstellungen.mithoeren_quelle;
    let fehlt = q.ist_systemton() && m.systemton_hinweis.is_some();
    let r = chip(
        ui,
        f,
        icon(q.art()),
        &kuerzen(&q.titel()),
        Some(q.art_titel()),
        fehlt,
        true,
    )
    .on_hover_text("Wem Tonfeder zuhört");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::MithoerenQuelle {
            Offen::Nichts
        } else {
            Offen::MithoerenQuelle
        }));
    }
    if m.offen == Offen::MithoerenQuelle {
        let offen = bausteine::popover(
            ui.ctx(),
            f,
            "mithoeren-quelle",
            r.rect,
            false,
            320.0,
            |ui| {
                quellenwahl(ui, m, f, a);
            },
        );
        if !offen {
            a.push(Aktion::Schliessen);
        }
    }
}

/// Die drei Abschnitte der Quellenwahl: Ausgang, Programm, Eingang.
fn quellenwahl(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let q = &m.einstellungen.mithoeren_quelle;
    let frei = !m.mithoeren.laeuft;
    egui::ScrollArea::vertical()
        .max_height(470.0)
        .show(ui, |ui| {
            if let Some(h) = &m.systemton_hinweis {
                bausteine::ueberschrift(ui, f, "AUSGANG UND PROGRAMM");
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(h)
                            .font(schrift(12.0))
                            .color(f.text_faint),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
            } else {
                // Ausgänge: „alles“ und jedes Ausgabegerät.
                let mut ausgaenge: Vec<Quelle> = vec![Quelle::Ausgang { geraet: None }];
                ausgaenge.extend(m.ausgaben.iter().map(|g| Quelle::Ausgang {
                    geraet: Some(g.clone()),
                }));
                if let Some(i) = abschnitt(ui, f, "AUSGANG", &ausgaenge, q, frei) {
                    a.push(Aktion::MithoerenQuelle(ausgaenge[i].clone()));
                    a.push(Aktion::Schliessen);
                }
                ui.add_space(8.0);
                // Programme, die gerade Ton abspielen.
                let mut programme: Vec<Quelle> =
                    m.programme.iter().cloned().map(Quelle::Programm).collect();
                // Die gewählte Quelle bleibt sichtbar, auch wenn ihr Programm
                // gerade schweigt.
                if let Quelle::Programm(p) = q {
                    if !m.programme.iter().any(|x| x.kennung == p.kennung) {
                        programme.insert(0, Quelle::Programm(p.clone()));
                    }
                }
                if programme.is_empty() {
                    bausteine::ueberschrift(ui, f, "PROGRAMM");
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Gerade spielt kein Programm etwas ab.")
                            .font(schrift(12.0))
                            .color(f.text_faint),
                    );
                } else if let Some(i) = abschnitt(ui, f, "PROGRAMM", &programme, q, frei) {
                    a.push(Aktion::MithoerenQuelle(programme[i].clone()));
                    a.push(Aktion::Schliessen);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if bausteine::textknopf(ui, f, "Programme neu einlesen", 11.5).clicked() {
                        a.push(Aktion::ProgrammeAktualisieren);
                    }
                });
                ui.add_space(10.0);
            }
            // Eingänge: Standard und jedes Eingabegerät.
            let mut eingaenge: Vec<Quelle> = vec![Quelle::Eingang { geraet: None }];
            eingaenge.extend(m.geraete.iter().map(|g| Quelle::Eingang {
                geraet: Some(g.clone()),
            }));
            if let Some(i) = abschnitt(ui, f, "EINGANG", &eingaenge, q, frei) {
                a.push(Aktion::MithoerenQuelle(eingaenge[i].clone()));
                a.push(Aktion::Schliessen);
            }
        });
    if !frei {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Zum Wechseln erst pausieren.")
                .font(schrift(11.0))
                .color(f.text_faint),
        );
    }
}

/// Ein Abschnitt der Quellenwahl als Liste; gibt den gewählten Index zurück.
fn abschnitt(
    ui: &mut Ui,
    f: &Farben,
    titel: &str,
    quellen: &[Quelle],
    aktuell: &Quelle,
    aktiv: bool,
) -> Option<usize> {
    let eintraege: Vec<_> = quellen
        .iter()
        .map(|x| {
            (
                x.titel(),
                None,
                x == aktuell || gleiches_programm(x, aktuell),
            )
        })
        .collect();
    wahl::liste(ui, f, titel, &eintraege, aktiv)
}

/// Ein Programm bleibt dasselbe, auch wenn sich sein Anzeigename ändert.
fn gleiches_programm(a: &Quelle, b: &Quelle) -> bool {
    match (a, b) {
        (
            Quelle::Programm(Programm { kennung: x, .. }),
            Quelle::Programm(Programm { kennung: y, .. }),
        ) => x == y,
        _ => false,
    }
}

/// Unter dieser Breite zeigt der Kopf seine Aktionen nur als Symbole.
const KOPF_SCHMAL: f32 = 560.0;

fn dokument(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let h = &m.mithoeren;
    let ms = &h.mitschrift;
    let schmal = ui.available_width() < KOPF_SCHMAL;
    // Kopf: Titel links, Aktionen rechts.
    egui::Frame::new()
        .inner_margin(Margin {
            left: 28,
            right: 28,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    kopf_aktionen(ui, m, f, a, schmal);
                    ui.add_space(8.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if h.titel_bearbeiten && !ms.id.is_empty() {
                            let mut titel = ms.titel.clone();
                            let feld = ui.add(
                                egui::TextEdit::singleline(&mut titel)
                                    .font(schrift_halbfett(17.0))
                                    .text_color(f.text_default)
                                    .desired_width(ui.available_width().clamp(120.0, 420.0)),
                            );
                            if feld.changed() {
                                a.push(Aktion::MitschriftTitel(titel));
                            }
                        } else {
                            let titel = if ms.titel.is_empty() {
                                "Neue Mitschrift"
                            } else {
                                ms.titel.as_str()
                            };
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(titel)
                                        .font(schrift_halbfett(17.0))
                                        .color(f.text_default),
                                )
                                .truncate(),
                            );
                        }
                    });
                });
            });
        });
    let y = ui.cursor().top();
    ui.painter().hline(
        ui.max_rect().x_range(),
        y - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );

    // Text, automatisch unten — außer man scrollt hoch.
    let rand = 28.0;
    let verfuegbar = ui.available_rect_before_wrap();
    let innen = Rect::from_min_max(
        pos2(verfuegbar.left() + rand, verfuegbar.top()),
        pos2(verfuegbar.right() - rand, verfuegbar.bottom()),
    );
    let mut kind = ui.new_child(egui::UiBuilder::new().max_rect(innen));
    let ui = &mut kind;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let fuss_hoehe = 56.0;
    let flaeche_h = (ui.available_height() - fuss_hoehe).max(80.0);
    let (flaeche, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), flaeche_h), Sense::hover());
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(flaeche));
    if ms.ist_leer() && h.offen.is_empty() {
        leer(&mut cu, f, flaeche);
    } else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut cu, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(16.0);
                for absatz in &ms.absaetze {
                    zeile(ui, f, absatz.start_ms, &absatz.text, false);
                }
                for (start, _) in &h.offen {
                    zeile(ui, f, *start, "…", true);
                }
                ui.add_space(12.0);
            });
    }

    // Fuß: Hinweis links, Knöpfe rechts.
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        if ui.available_width() >= thema::SIZE_FORMULAR {
            let links = ui.cursor().min.x;
            ui.add_space(14.0);
            let text = ui.label(
                egui::RichText::new("Nur Text wird gespeichert, kein Audio.")
                    .font(schrift(12.0))
                    .color(f.text_faint),
            );
            // Auf der Höhe des Textes, nicht am oberen Rand der Zeile.
            Icon::Hinweis.malen(
                ui,
                Rect::from_center_size(
                    egui::pos2(links + 6.0, text.rect.center().y),
                    vec2(12.0, 12.0),
                ),
                f.text_faint,
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let aktiv = !ms.ist_leer();
            super::export(ui, f, aktiv, a);
            if knopf(
                ui,
                f,
                Knopfart::Geist,
                Some(Icon::Kopieren),
                "Kopieren",
                aktiv,
            )
            .clicked()
            {
                a.push(Aktion::MitschriftKopieren);
            }
        });
    });
}

/// Rechts im Kopf (von rechts nach links): Löschen, Titel, Neu.
fn kopf_aktionen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>, schmal: bool) {
    let h = &m.mithoeren;
    let gespeichert = !h.mitschrift.id.is_empty();
    let mut taste = |ui: &mut Ui, icon: Icon, name: &str, aktiv: bool, aktion: Aktion| {
        let r = if schmal {
            bausteine::iconknopf(ui, f, icon, 15.0, name, false)
        } else {
            knopf(ui, f, Knopfart::GeistKlein, Some(icon), name, aktiv)
        };
        if r.clicked() && aktiv {
            a.push(aktion);
        }
    };
    if gespeichert {
        taste(
            ui,
            Icon::Papierkorb,
            "Löschen",
            !h.laeuft,
            Aktion::Oeffnen(Offen::MitschriftLoeschen),
        );
        let (icon, name) = if h.titel_bearbeiten {
            (Icon::Haken, "Fertig")
        } else {
            (Icon::Bearbeiten, "Titel")
        };
        taste(
            ui,
            icon,
            name,
            true,
            Aktion::MitschriftTitelBearbeiten(!h.titel_bearbeiten),
        );
    }
    if !h.mitschrift.ist_leer() {
        taste(
            ui,
            Icon::Datei,
            "Neue Mitschrift",
            !h.laeuft,
            Aktion::MitschriftNeu,
        );
    }
}

/// Ein Absatz: Zeit links in einer schmalen Spalte, Text rechts.
fn zeile(ui: &mut Ui, f: &Farben, start_ms: u64, text: &str, offen: bool) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let (zeit, _) = ui.allocate_exact_size(vec2(64.0, 22.0), Sense::hover());
        ui.painter().text(
            pos2(zeit.left(), zeit.top() + 3.0),
            egui::Align2::LEFT_TOP,
            mm_ss(start_ms),
            schrift_mittel(12.0),
            f.text_faint,
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .font(schrift(15.0))
                    .color(if offen { f.text_faint } else { f.text_default }),
            )
            .wrap(),
        );
    });
    ui.add_space(14.0);
}

fn leer(ui: &mut Ui, f: &Farben, flaeche: Rect) {
    let c = pos2(flaeche.center().x, flaeche.center().y - 10.0);
    Icon::Ohr.malen(
        ui,
        Rect::from_center_size(c - vec2(0.0, 40.0), vec2(30.0, 30.0)),
        f.text_faint,
    );
    ui.painter().text(
        c,
        egui::Align2::CENTER_CENTER,
        "Noch nichts mitgeschrieben",
        schrift_mittel(15.0),
        f.text_muted,
    );
    let breite = (flaeche.width() - 80.0).clamp(200.0, 460.0);
    let g = ui.painter().layout(
        "Wähl oben die Quelle und klick auf den Knopf. Pausieren und weitermachen hängt an denselben Text an."
            .to_string(),
        schrift(12.5),
        f.text_faint,
        breite,
    );
    let links = c.x - g.size().x / 2.0;
    ui.painter()
        .galley(pos2(links, c.y + 16.0), g, f.text_faint);
}
