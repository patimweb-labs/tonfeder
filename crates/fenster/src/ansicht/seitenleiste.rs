//! Seitenleiste: Marke, Verlauf, Modellkarte.

use tonfeder_domain::gespraech::Gespraech;
use tonfeder_domain::mithoeren::{mm_ss, Mitschrift};
use tonfeder_domain::verlauf::{dauer, zeitpunkt, Eintrag};
use tonfeder_oberflaeche::bausteine::{self, funke, iconknopf};
use tonfeder_oberflaeche::egui::{self, pos2, vec2, Align2, CornerRadius, Rect, Sense, Stroke, Ui};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben};

use crate::aktion::{Aktion, FensterBefehl};
use crate::ansicht::wahl;
use crate::modell::{
    Bereich, Bildschirm, GespraechZustand, Modell, MotorStatus, Offen, Plattform, Reiter,
};

/// Wo die Marke beginnt: auf dem Mac nach den drei Fensterknöpfen.
pub fn marken_einzug(p: Plattform) -> f32 {
    match p {
        Plattform::Mac => thema::SIZE_AMPEL_ABSTAND + 23.0 * 2.0 + 14.0 + 16.0,
        Plattform::Linux | Plattform::Windows => 20.0,
    }
}

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let breite = ui.available_width();
    // Markenzeile, zugleich Ziehfläche.
    let (rect, zug) =
        ui.allocate_exact_size(vec2(breite, thema::SIZE_KOPF), Sense::click_and_drag());
    if zug.drag_started() {
        a.push(Aktion::Fenster(FensterBefehl::Ziehen));
    }
    if zug.double_clicked() {
        a.push(Aktion::Fenster(FensterBefehl::Maximieren));
    }
    let x = rect.left() + marken_einzug(m.plattform);
    let mut k = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(
                pos2(x, rect.center().y - 13.0),
                vec2(200.0, 26.0),
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    k.label(bausteine::gesperrt(
        "Tonfeder",
        schrift_halbfett(thema::FONT_SIZE_LG),
        f.text_default,
        -0.1,
    ));

    // Bereichsumschalter Diktate | Gespräche.
    ui.add_space(10.0);
    segment(ui, m, f, a);
    ui.add_space(10.0);

    let karte_hoehe = 112.0;
    let liste_hoehe = (ui.available_height() - karte_hoehe).max(0.0);
    let (liste, _) = ui.allocate_exact_size(vec2(breite, liste_hoehe), Sense::hover());
    let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(liste));
    match m.bereich {
        Bereich::Gespraeche => gespraeche_liste(&mut lu, m, f, a),
        Bereich::Mithoeren => mitschriften_liste(&mut lu, m, f, a),
        Bereich::Diktate => verlauf_liste(&mut lu, m, f, a),
    }
    modellkarte(ui, m, f, a);
}

/// Umschalter „Diktate | Gespräche | Mithören“ als Segment.
fn segment(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let breite = ui.available_width() - 20.0;
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(breite, 38.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), f.bg_hover);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(thema::SIZE_RAND, f.border_subtle),
            egui::StrokeKind::Inside,
        );
        let h = rect.shrink(3.0);
        let halb = h.width() / 3.0;
        for (i, (name, b)) in [
            ("Diktate", Bereich::Diktate),
            ("Gespräche", Bereich::Gespraeche),
            ("Mithören", Bereich::Mithoeren),
        ]
        .into_iter()
        .enumerate()
        {
            let feld = Rect::from_min_size(
                pos2(h.left() + i as f32 * halb, h.top()),
                vec2(halb, h.height()),
            );
            let gewaehlt = m.bereich == b;
            let r = ui.interact(feld, ui.scope_id().with(("segment", i)), Sense::click());
            if gewaehlt {
                ui.painter()
                    .rect_filled(feld, CornerRadius::same(7), f.bg_raised);
                ui.painter().rect_stroke(
                    feld,
                    CornerRadius::same(7),
                    Stroke::new(thema::SIZE_RAND, f.border_subtle),
                    egui::StrokeKind::Inside,
                );
            }
            ui.painter().text(
                feld.center(),
                Align2::CENTER_CENTER,
                name,
                if gewaehlt {
                    schrift_halbfett(13.0)
                } else {
                    schrift_mittel(13.0)
                },
                if gewaehlt {
                    f.text_default
                } else {
                    f.text_muted
                },
            );
            if bausteine::klickbar(r, true, name).clicked() {
                a.push(Aktion::BereichWaehlen(b));
            }
        }
    });
}

/// Die gewohnte Verlaufsliste (Diktate).
fn verlauf_liste(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    ui.horizontal(|ui| {
        ui.set_height(18.0);
        ui.add_space(20.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        bausteine::ueberschrift(ui, f, "VERLAUF");
        if !m.verlauf.eintraege.is_empty() {
            ui.label(
                egui::RichText::new(m.verlauf.eintraege.len().to_string())
                    .font(schrift_halbfett(11.0))
                    .color(bausteine::mit_alpha(f.text_faint, 0.8)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                let r = iconknopf(ui, f, Icon::Mehr, 13.0, "Verlauf", false);
                if r.clicked() {
                    a.push(Aktion::Oeffnen(Offen::VerlaufMenue));
                }
                if m.offen == Offen::VerlaufMenue
                    && !bausteine::popover(
                        ui.ctx(),
                        f,
                        "verlauf-menue",
                        r.rect,
                        false,
                        180.0,
                        |ui| {
                            if bausteine::menuezeile(ui, f, "Verlauf leeren …", None, false, true)
                                .clicked()
                            {
                                a.push(Aktion::Oeffnen(Offen::VerlaufLeeren));
                            }
                        },
                    )
                {
                    a.push(Aktion::Schliessen);
                }
            });
        }
    });
    ui.add_space(6.0);
    if m.verlauf.eintraege.is_empty() {
        leer(ui, f);
    } else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                for e in &m.verlauf.eintraege {
                    zeile(ui, m, f, e, a);
                }
                ui.add_space(10.0);
            });
    }
}

/// Die Gesprächsliste (neueste zuerst, laufendes Gespräch oben).
fn gespraeche_liste(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    ui.horizontal(|ui| {
        ui.set_height(18.0);
        ui.add_space(20.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        bausteine::ueberschrift(ui, f, "GESPRÄCHE");
        let n =
            m.gespraeche.len() + usize::from(matches!(m.gespraech, GespraechZustand::Laeuft(_)));
        if n > 0 {
            ui.label(
                egui::RichText::new(n.to_string())
                    .font(schrift_halbfett(11.0))
                    .color(bausteine::mit_alpha(f.text_faint, 0.8)),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Rechts denselben Rand lassen wie die Verlaufsliste, sonst ragt
            // „+ Neues“ über den Rand zur Trennlinie.
            ui.add_space(14.0);
            if bausteine::textknopf(ui, f, "+ Neues", 11.5).clicked() {
                a.push(Aktion::GespraechNeu);
            }
        });
    });
    ui.add_space(6.0);
    let laeuft_was = matches!(m.gespraech, GespraechZustand::Laeuft(_));
    if !laeuft_was && m.gespraeche.is_empty() {
        leer_gespraeche(ui, f);
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            if let GespraechZustand::Laeuft(l) = &m.gespraech {
                gespraech_zeile(ui, m, f, a, &l.gespraech, true);
            }
            for g in &m.gespraeche {
                gespraech_zeile(ui, m, f, a, g, false);
            }
            ui.add_space(10.0);
        });
}

/// Die Mitschriften (Mithören), neueste zuerst.
fn mitschriften_liste(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    ui.horizontal(|ui| {
        ui.set_height(18.0);
        ui.add_space(20.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        bausteine::ueberschrift(ui, f, "MITSCHRIFTEN");
        if !m.mitschriften.is_empty() {
            ui.label(
                egui::RichText::new(m.mitschriften.len().to_string())
                    .font(schrift_halbfett(11.0))
                    .color(bausteine::mit_alpha(f.text_faint, 0.8)),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0);
            if !m.mithoeren.laeuft && bausteine::textknopf(ui, f, "+ Neue", 11.5).clicked() {
                a.push(Aktion::MitschriftNeu);
            }
        });
    });
    ui.add_space(6.0);
    if m.mitschriften.is_empty() {
        leer_liste(
            ui,
            f,
            Icon::Ohr,
            "Noch keine Mitschriften",
            "Hör einer Quelle zu.",
        );
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            for ms in &m.mitschriften {
                mitschrift_zeile(ui, m, f, a, ms);
            }
            ui.add_space(10.0);
        });
}

/// Eine Mitschrift als Karte: Titel, darunter Quelle und gehörte Zeit.
fn mitschrift_zeile(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>, ms: &Mitschrift) {
    let breite = ui.available_width() - 20.0;
    let gezeigt = m.mithoeren.mitschrift.id == ms.id;
    let laeuft = gezeigt && m.mithoeren.laeuft;
    // Während des Zuhörens bleibt man bei der laufenden Mitschrift.
    let aktiv = !m.mithoeren.laeuft && !gezeigt;
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let (rect, r) = ui.allocate_exact_size(
            vec2(breite, 58.0),
            if aktiv {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let ecke = CornerRadius::same(12);
        if gezeigt {
            ui.painter().rect_filled(rect, ecke, f.bg_raised);
            ui.painter().rect_stroke(
                rect,
                ecke,
                Stroke::new(thema::SIZE_RAND, f.border_subtle),
                egui::StrokeKind::Inside,
            );
        } else if ui.rect_contains_pointer(rect) && aktiv {
            ui.painter()
                .rect_filled(rect, ecke, bausteine::mit_alpha(f.bg_raised, 0.5));
        }
        let y0 = rect.top() + 11.0;
        let mut x = rect.left() + 12.0;
        if laeuft {
            bausteine::punkt(ui, pos2(x + 4.0, y0 + 7.0), 8.0, f.akzent_normal, true);
            x += 20.0;
        }
        let rechts = rect.right() - 12.0;
        let zeit = ui
            .painter()
            .layout_no_wrap(mm_ss(ms.dauer), schrift(11.0), f.text_faint);
        let einzeilig = |text: String, font, farbe, breite: f32| {
            let mut job = egui::text::LayoutJob::simple(text, font, farbe, breite.max(20.0));
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.painter().layout_job(job)
        };
        let titel = einzeilig(
            ms.titel.clone(),
            if gezeigt {
                schrift_halbfett(14.0)
            } else {
                schrift(14.0)
            },
            f.text_default,
            rechts - x,
        );
        ui.painter().galley(pos2(x, y0), titel, f.text_default);
        let unter = einzeilig(
            ms.quelle.clone(),
            schrift(12.0),
            f.text_muted,
            rechts - zeit.size().x - 10.0 - x,
        );
        let y1 = y0 + 22.0;
        ui.painter().galley(
            pos2(x, y1 - unter.size().y / 2.0 + 6.0),
            unter,
            f.text_muted,
        );
        ui.painter().galley(
            pos2(rechts - zeit.size().x, y1 - zeit.size().y / 2.0 + 6.0),
            zeit,
            f.text_faint,
        );
        if aktiv && bausteine::klickbar(r, true, &ms.titel).clicked() {
            a.push(Aktion::MitschriftOeffnen(ms.id.clone()));
        }
    });
}

/// Leere Liste: Symbol, Zeile, kleiner Hinweis.
fn leer_liste(ui: &mut Ui, f: &Farben, icon: Icon, zeile: &str, hinweis: &str) {
    let r = ui.max_rect();
    let c = pos2(r.center().x, r.center().y - 20.0);
    icon.malen(
        ui,
        Rect::from_center_size(c - vec2(0.0, 28.0), vec2(22.0, 22.0)),
        f.text_faint,
    );
    ui.painter().text(
        c,
        Align2::CENTER_CENTER,
        zeile,
        schrift_mittel(12.5),
        f.text_muted,
    );
    ui.painter().text(
        c + vec2(0.0, 19.0),
        Align2::CENTER_CENTER,
        hinweis,
        schrift(11.5),
        f.text_faint,
    );
}

fn leer_gespraeche(ui: &mut Ui, f: &Farben) {
    let r = ui.max_rect();
    let c = pos2(r.center().x, r.center().y - 20.0);
    Icon::Personen.malen(
        ui,
        Rect::from_center_size(c - vec2(0.0, 28.0), vec2(22.0, 22.0)),
        f.text_faint,
    );
    ui.painter().text(
        c,
        Align2::CENTER_CENTER,
        "Noch keine Gespräche",
        schrift_mittel(12.5),
        f.text_muted,
    );
    ui.painter().text(
        c + vec2(0.0, 19.0),
        Align2::CENTER_CENTER,
        "Schreib ein Gespräch mit.",
        schrift(11.5),
        f.text_faint,
    );
}

fn gespraech_zeile(
    ui: &mut Ui,
    m: &Modell,
    f: &Farben,
    a: &mut Vec<Aktion>,
    g: &Gespraech,
    laeuft: bool,
) {
    let breite = ui.available_width() - 20.0;
    let aktiv = !matches!(m.gespraech, GespraechZustand::Laeuft(_));
    let jetzt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let (rect, r) = ui.allocate_exact_size(
            vec2(breite, 74.0),
            if aktiv {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let ueber = ui.rect_contains_pointer(rect);
        let ecke = CornerRadius::same(12);
        if laeuft {
            ui.painter().rect_filled(rect, ecke, f.bg_raised);
            ui.painter().rect_stroke(
                rect,
                ecke,
                Stroke::new(thema::SIZE_RAND, f.border_subtle),
                egui::StrokeKind::Inside,
            );
        } else if ueber && aktiv {
            ui.painter()
                .rect_filled(rect, ecke, bausteine::mit_alpha(f.bg_raised, 0.5));
        }
        let y0 = rect.top() + 12.0;
        let mut x = rect.left() + 12.0;
        if laeuft {
            bausteine::punkt(ui, pos2(x + 4.0, y0 + 6.0), 8.0, f.warnung_normal, true);
            x += 20.0;
        }
        // Titel (bzw. „Jetzt · Alles“).
        let titel = if laeuft {
            format!("Jetzt · {}", g.quelle)
        } else {
            g.titel.clone()
        };
        // Zeit rechts zuerst: Titel und Teilnehmer bekommen nur den Rest und
        // werden mit „…“ gekürzt, statt in die Zeit oder aus der Karte zu laufen.
        let seit = if laeuft {
            zeit_dauer(g.dauer)
        } else {
            zeitpunkt(g.beginn as f64, jetzt, crate::zeit::ortsversatz())
        };
        let seit_galley = ui
            .painter()
            .layout_no_wrap(seit, schrift(11.0), f.text_faint);
        let rechts = rect.right() - 12.0;
        let einzeilig = |text: String, font, farbe, breite: f32| {
            let mut job = egui::text::LayoutJob::simple(text, font, farbe, breite.max(20.0));
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.painter().layout_job(job)
        };
        let titel_galley = einzeilig(
            titel.clone(),
            if laeuft {
                schrift_halbfett(14.0)
            } else {
                schrift(14.0)
            },
            f.text_default,
            rechts - x,
        );
        ui.painter()
            .galley(pos2(x, y0), titel_galley, f.text_default);
        // Untertitel: Teilnehmer.
        let unter = einzeilig(
            teilnehmer(g),
            schrift(12.0),
            f.text_muted,
            rechts - seit_galley.size().x - 10.0 - x,
        );
        ui.painter().galley(
            pos2(x, y0 + 22.0 - unter.size().y / 2.0),
            unter,
            f.text_muted,
        );
        ui.painter().galley(
            pos2(
                rechts - seit_galley.size().x,
                y0 + 22.0 - seit_galley.size().y / 2.0,
            ),
            seit_galley,
            f.text_faint,
        );
        if aktiv && bausteine::klickbar(r, true, &titel).clicked() {
            a.push(Aktion::GespraechOeffnen(g.id.clone()));
        }
    });
}

fn teilnehmer(g: &Gespraech) -> String {
    let namen: Vec<String> = g
        .sprecher
        .iter()
        .map(|s| {
            if s.ist_ich {
                "Ich".to_string()
            } else {
                g.sprecher_name(&s.id)
            }
        })
        .collect();
    namen.join(", ")
}

fn zeit_dauer(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn leer(ui: &mut Ui, f: &Farben) {
    let r = ui.max_rect();
    let c = pos2(r.center().x, r.center().y - 20.0);
    let s = ui.painter();
    let _ = s;
    Icon::Welle.malen(
        ui,
        Rect::from_center_size(c - vec2(0.0, 28.0), vec2(22.0, 22.0)),
        f.text_faint,
    );
    ui.painter().text(
        c,
        egui::Align2::CENTER_CENTER,
        "Noch keine Diktate",
        schrift_mittel(12.5),
        f.text_muted,
    );
    ui.painter().text(
        c + vec2(0.0, 19.0),
        egui::Align2::CENTER_CENTER,
        "Was du diktierst, landet hier.",
        schrift(11.5),
        f.text_faint,
    );
}

fn zeile(ui: &mut Ui, m: &Modell, f: &Farben, e: &Eintrag, a: &mut Vec<Aktion>) {
    let breite = ui.available_width() - 20.0;
    let aktiv = !m.beschaeftigt();
    let text = e.text.replace('\n', " ");
    let mut job = bausteine::gesperrt(&text, schrift(thema::FONT_SIZE_MD), f.text_default, 0.0);
    job.wrap.max_width = breite - 20.0 - 18.0;
    job.wrap.max_rows = 2;
    let galley = ui.painter().layout_job(job);
    let hoehe = 9.0 + galley.size().y + 5.0 + 13.0 + 9.0;
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let (rect, r) = ui.allocate_exact_size(
            vec2(breite, hoehe),
            if aktiv {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let gewaehlt = m.aktueller_eintrag.as_deref() == Some(e.id.as_str());
        let ueber = ui.rect_contains_pointer(rect);
        let ecke = CornerRadius::same(9);
        if gewaehlt {
            ui.painter().rect_filled(rect, ecke, f.bg_raised);
            ui.painter().rect_stroke(
                rect,
                ecke,
                Stroke::new(thema::SIZE_RAND, f.border_subtle),
                egui::StrokeKind::Inside,
            );
        } else if ueber {
            ui.painter()
                .rect_filled(rect, ecke, bausteine::mit_alpha(f.bg_raised, 0.5));
        }
        ui.painter()
            .galley(rect.min + vec2(10.0, 9.0), galley.clone(), f.text_default);
        let y = rect.top() + 9.0 + galley.size().y + 5.0;
        let mut k = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(rect.left() + 10.0, y),
                    vec2(36.0, 13.0),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        funke(&mut k, f, &e.spark);
        ui.painter().text(
            pos2(rect.left() + 10.0 + 36.0 + 8.0, y + 6.5),
            egui::Align2::LEFT_CENTER,
            dauer(e.seconds),
            schrift(10.5),
            f.text_faint,
        );
        let jetzt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        ui.painter().text(
            pos2(rect.right() - 10.0, y + 6.5),
            egui::Align2::RIGHT_CENTER,
            zeitpunkt(e.unix_sekunden(), jetzt, crate::zeit::ortsversatz()),
            schrift(10.5),
            f.text_faint,
        );
        let r = bausteine::klickbar(r, aktiv, &text);
        if r.clicked() {
            a.push(Aktion::VerlaufWaehlen(e.id.clone()));
        }
        r.context_menu(|ui| {
            if ui.button("Kopieren").clicked() {
                a.push(Aktion::VerlaufKopieren(e.id.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button("Löschen").clicked() {
                a.push(Aktion::VerlaufLoeschen(e.id.clone()));
                ui.close();
            }
        });
        if ueber && aktiv {
            let pk = Rect::from_min_size(
                pos2(rect.right() - 28.0, rect.top() + 6.0),
                vec2(22.0, 22.0),
            );
            let mut kk = ui.new_child(egui::UiBuilder::new().max_rect(pk));
            let ueber_pk = kk.rect_contains_pointer(pk);
            kk.painter().circle_filled(pk.center(), 11.0, f.bg_raised);
            kk.painter().circle_stroke(
                pk.center(),
                10.5,
                Stroke::new(
                    1.0,
                    if ueber_pk {
                        bausteine::mit_alpha(f.akzent_normal, 0.3)
                    } else {
                        f.border_subtle
                    },
                ),
            );
            if iconknopf(&mut kk, f, Icon::Papierkorb, 11.0, "Löschen", true).clicked() {
                a.push(Aktion::VerlaufLoeschen(e.id.clone()));
            }
        }
    });
}

fn modellkarte(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let k = m.modell();
    let (status, farbe) = match (&m.status, m.bildschirm()) {
        (MotorStatus::Download { anteil, .. }, _) => (
            format!("Wird geladen · {} %", (anteil * 100.0) as u32),
            f.warnung_normal,
        ),
        (MotorStatus::StartFehler(_), _) => ("Ließ sich nicht laden".into(), f.akzent_normal),
        (_, Bildschirm::KeinModell) => (
            format!("Nicht geladen · {} MB", k.megabytes()),
            f.text_faint,
        ),
        (MotorStatus::Startet { seit_s, .. }, _) => {
            (format!("Startet … {seit_s} s"), f.warnung_normal)
        }
        (MotorStatus::Pruefen, _) => ("Wird geprüft …".into(), f.warnung_normal),
        _ => (format!("Bereit · {}", k.sprachen_text), f.ok_normal),
    };
    let rand = 12.0;
    let breite = ui.available_width() - 2.0 * rand;
    let oben = ui.cursor().min + vec2(rand, rand);
    let karte = Rect::from_min_size(oben, vec2(breite, 112.0 - 2.0 * rand));
    let p = ui.painter();
    p.rect_filled(karte, CornerRadius::same(12), f.bg_raised);
    p.rect_stroke(
        karte,
        CornerRadius::same(12),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        egui::StrokeKind::Inside,
    );
    // Obere Hälfte: Modell, klickbar.
    let kopf = Rect::from_min_size(karte.min, vec2(breite, 50.0));
    let r = ui.interact(kopf, ui.scope_id().with("modellkarte"), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(
            kopf.shrink(1.0),
            CornerRadius {
                nw: 11,
                ne: 11,
                sw: 0,
                se: 0,
            },
            f.bg_hover,
        );
    }
    let symbol = Rect::from_min_size(kopf.min + vec2(10.0, 10.0), vec2(30.0, 30.0));
    ui.painter()
        .rect_filled(symbol, CornerRadius::same(7), f.bg_hover);
    Icon::Welle.malen(ui, symbol.shrink(8.0), f.akzent_normal);
    ui.painter().text(
        pos2(symbol.right() + 10.0, kopf.top() + 17.0),
        egui::Align2::LEFT_CENTER,
        k.titel,
        schrift_halbfett(13.0),
        f.text_default,
    );
    bausteine::punkt(
        ui,
        pos2(symbol.right() + 13.0, kopf.top() + 34.0),
        6.0,
        farbe,
        false,
    );
    ui.painter().text(
        pos2(symbol.right() + 21.0, kopf.top() + 34.0),
        egui::Align2::LEFT_CENTER,
        status,
        schrift(11.5),
        f.text_faint,
    );
    Icon::Auswahl.malen(
        ui,
        Rect::from_center_size(pos2(kopf.right() - 18.0, kopf.center().y), vec2(12.0, 12.0)),
        f.text_faint,
    );
    let r = bausteine::klickbar(r, true, "Modell wechseln").on_hover_text("Modell wechseln");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::ModellKarte {
            Offen::Nichts
        } else {
            Offen::ModellKarte
        }));
    }
    if m.offen == Offen::ModellKarte
        && !bausteine::popover(ui.ctx(), f, "modell-karte", kopf, true, 360.0, |ui| {
            wahl::modellwahl(ui, m, f, a)
        })
    {
        a.push(Aktion::Schliessen);
    }
    ui.painter().hline(
        (karte.left() + 10.0)..=(karte.right() - 10.0),
        kopf.bottom(),
        Stroke::new(1.0, f.border_subtle),
    );
    // Untere Hälfte: Aufnahmen, Einstellungen.
    let fuss = Rect::from_min_max(
        pos2(karte.left() + 10.0, kopf.bottom() + 1.0),
        pos2(karte.right() - 10.0, karte.bottom()),
    );
    let mut fu = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(fuss)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if fussknopf(&mut fu, f, Icon::Ordner, "Aufnahmen").clicked() {
        a.push(Aktion::AufnahmenZeigen);
    }
    fu.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if fussknopf(ui, f, Icon::Einstellungen, "Einstellungen").clicked() {
            a.push(Aktion::Oeffnen(Offen::Einstellungen(Reiter::Allgemein)));
        }
    });
}

fn fussknopf(ui: &mut Ui, f: &Farben, icon: Icon, text: &str) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), schrift(12.0), f.text_muted);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 24.0), Sense::click());
    let farbe = if r.hovered() {
        f.text_default
    } else {
        f.text_muted
    };
    icon.malen(
        ui,
        Rect::from_center_size(pos2(rect.left() + 7.0, rect.center().y), vec2(14.0, 14.0)),
        farbe,
    );
    ui.painter().galley(
        pos2(rect.left() + 22.0, rect.center().y - g.size().y / 2.0),
        g,
        farbe,
    );
    bausteine::klickbar(r, true, text)
}
