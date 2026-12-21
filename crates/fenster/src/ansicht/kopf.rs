//! Der Kopf der Hauptspalte: Status rechts, sonst Ziehfläche des Fensters.

use tonfeder_domain::einstellungen::Einfuegen;
use tonfeder_domain::ptt::PortalStand;
use tonfeder_oberflaeche::bausteine::{self, iconknopf, knopf, pille, schalter, Knopfart};
use tonfeder_oberflaeche::egui::{
    self, pos2, vec2, Align, CornerRadius, Layout, Rect, Sense, Stroke, Ui,
};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben};

use crate::aktion::{Aktion, FensterBefehl};
use crate::ansicht::wahl;
use crate::modell::{
    Bildschirm, FreigabeStand, Modell, MotorStatus, Offen, Plattform, Problem, Reiter,
};

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let breite = ui.available_width();
    let (rect, zug) =
        ui.allocate_exact_size(vec2(breite, thema::SIZE_KOPF), Sense::click_and_drag());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );
    if zug.drag_started() {
        a.push(Aktion::Fenster(FensterBefehl::Ziehen));
    }
    if zug.double_clicked() {
        a.push(Aktion::Fenster(FensterBefehl::Maximieren));
    }
    let innen = rect.shrink2(vec2(16.0, 0.0));
    let mut kind = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(innen)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let ui = &mut kind;
    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
    if m.plattform.eigene_fensterknoepfe() {
        fensterknoepfe(ui, f, a);
        ui.add_space(8.0);
    }
    if breite < thema::SIZE_KOMPAKT {
        if breite >= thema::SIZE_CHRONIK || m.plattform.eigene_fensterknoepfe() {
            motor_pille(ui, m, f, a);
        } else {
            ui.label(
                egui::RichText::new("Tonfeder")
                    .font(schrift_halbfett(thema::FONT_SIZE_LG))
                    .color(f.text_default),
            );
        }
        return;
    }
    motor_pille(ui, m, f, a);
    let r = pille(ui, f, None, Some(Icon::Schloss), "Lokal")
        .on_hover_text("Die Spracherkennung läuft auf diesem Rechner.");
    let _ = r;
    ptt_pille(ui, m, f, a);
}

fn fensterknoepfe(ui: &mut Ui, f: &Farben, a: &mut Vec<Aktion>) {
    for (icon, befehl, name) in [
        (Icon::Schliessen, FensterBefehl::Schliessen, "Schließen"),
        (Icon::Maximieren, FensterBefehl::Maximieren, "Maximieren"),
        (Icon::Minimieren, FensterBefehl::Minimieren, "Minimieren"),
    ] {
        let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
        let flaeche = if r.hovered() { f.bg_hover } else { f.bg_raised };
        ui.painter().circle_filled(rect.center(), 12.0, flaeche);
        ui.painter().circle_stroke(
            rect.center(),
            11.5,
            Stroke::new(thema::SIZE_RAND, f.border_subtle),
        );
        icon.malen(
            ui,
            Rect::from_center_size(rect.center(), vec2(12.0, 12.0)),
            f.text_muted,
        );
        if bausteine::klickbar(r, true, name).clicked() {
            a.push(Aktion::Fenster(befehl));
        }
    }
}

fn motor_pille(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let titel = m.modell().titel;
    let (farbe, text) = match (&m.status, m.bildschirm()) {
        (MotorStatus::Download { anteil, .. }, _) => (
            f.warnung_normal,
            format!("Lädt {} %", (anteil * 100.0) as u32),
        ),
        (MotorStatus::StartFehler(_), _) => (f.akzent_normal, format!("{titel} · Fehler")),
        (_, Bildschirm::KeinModell) => (f.text_faint, "Kein Modell".into()),
        (MotorStatus::Startet { seit_s, .. }, _) => {
            (f.warnung_normal, format!("{titel} · lädt {seit_s} s"))
        }
        (_, Bildschirm::Vorbereiten) => (f.warnung_normal, format!("{titel} · prüft")),
        (_, Bildschirm::Aufnahme) => (f.akzent_normal, "Hört zu".into()),
        (_, Bildschirm::Erkennt) => (f.warnung_normal, "Dekodiert …".into()),
        _ => (f.ok_normal, titel.to_string()),
    };
    let r = pille(ui, f, Some(farbe), None, &text).on_hover_text("Modell wechseln");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::ModellKopf {
            Offen::Nichts
        } else {
            Offen::ModellKopf
        }));
    }
    if m.offen == Offen::ModellKopf
        && !bausteine::popover(ui.ctx(), f, "modell-kopf", r.rect, false, 360.0, |ui| {
            wahl::modellwahl(ui, m, f, a)
        })
    {
        a.push(Aktion::Schliessen);
    }
}

fn ptt_text(m: &Modell) -> String {
    let e = &m.einstellungen;
    if !e.ptt_an {
        "Push-to-Talk aus".into()
    } else if m.portal == PortalStand::Fragt {
        "Taste wird angefragt …".into()
    } else if !m.ptt_freigabe {
        if m.plattform == Plattform::Linux {
            "Taste fehlt".into()
        } else {
            "Freigabe fehlt".into()
        }
    } else if let PortalStand::Bereit { taste: Some(t) } = &m.portal {
        format!("{t} halten")
    } else {
        match &e.ziel_name {
            Some(ziel) if e.ziel_app.is_some() => {
                format!("{} → {ziel}", e.ptt_taste.kurz_fuer(m.plattform.kennung()))
            }
            _ => format!("{} halten", e.ptt_taste.kurz_fuer(m.plattform.kennung())),
        }
    }
}

fn ptt_pille(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let e = &m.einstellungen;
    let farbe = if !e.ptt_an {
        f.text_faint
    } else if m.ptt_gehalten {
        f.akzent_normal
    } else if m.ptt_freigabe {
        f.ok_normal
    } else {
        f.warnung_normal
    };
    let r = pille(ui, f, Some(farbe), Some(Icon::Tastatur), &ptt_text(m))
        .on_hover_text("Push-to-Talk: Taste halten, sprechen, loslassen");
    if r.clicked() {
        a.push(Aktion::Oeffnen(if m.offen == Offen::PttSchnell {
            Offen::Nichts
        } else {
            Offen::PttSchnell
        }));
    }
    if m.offen == Offen::PttSchnell
        && !bausteine::popover(ui.ctx(), f, "ptt", r.rect, false, 300.0, |ui| {
            ptt_schnell(ui, m, f, a)
        })
    {
        a.push(Aktion::Schliessen);
    }
}

fn zeile(ui: &mut Ui, f: &Farben, titel: &str, inhalt: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(
            egui::RichText::new(titel)
                .font(schrift(12.5))
                .color(f.text_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), inhalt);
    });
}

fn ptt_schnell(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let e = &m.einstellungen;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new("Push-to-Talk")
                    .font(schrift_halbfett(13.0))
                    .color(f.text_default),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("Diktieren in jede App")
                    .font(schrift(11.5))
                    .color(f.text_faint),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut an = e.ptt_an;
            if schalter(ui, f, &mut an, true, "Push-to-Talk").changed() {
                a.push(Aktion::PttAn(an));
            }
        });
    });
    ui.add_space(12.0);
    if e.ptt_an && !m.ptt_freigabe {
        freigabe_hinweis(ui, m, f, a);
        ui.add_space(12.0);
    }
    let aktiv = e.ptt_an;
    if m.plattform.waehlt_taste() && (m.ptt_freigabe || m.plattform != Plattform::Linux) {
        zeile(ui, f, "Taste", |ui| wahl::tastenkappe(ui, m, f, a, aktiv));
    }
    if !m.laufende_apps.is_empty() {
        zeile(ui, f, "Ziel", |ui| wahl::zielwahl(ui, m, f, a, aktiv));
    }
    zeile(ui, f, "Einfügen", |ui| {
        if let Some(i) = wahl::aufklapp(
            ui,
            f,
            "Einfügen",
            e.einfuegen.titel(),
            &Einfuegen::ALLE.map(|t| t.titel()),
            aktiv,
        ) {
            a.push(Aktion::EinfuegenArt(Einfuegen::ALLE[i]));
        }
    });
    zeile(ui, f, "Danach ↩", |ui| {
        let mut an = e.enter_danach;
        if schalter(ui, f, &mut an, aktiv, "Danach Enter drücken").changed() {
            a.push(Aktion::EnterDanach(an));
        }
    });
    ui.add_space(10.0);
    let text = match m.plattform {
        Plattform::Mac => "Halten, sprechen, loslassen. Esc verwirft. Kurze Tipper und Kürzel wie ⌥L lösen nichts aus.",
        Plattform::Windows => "Halten, sprechen, loslassen. Esc verwirft. Kurze Tipper und Kürzel wie Strg+L lösen nichts aus.",
        Plattform::Linux => "Halten, sprechen, loslassen. Esc verwirft. Kurze Tipper und Kürzel wie Strg+L lösen nichts aus.",
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(schrift(11.5))
                .color(f.text_faint),
        )
        .wrap(),
    );
    bausteine::linie(ui, f, 12.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
    let farbe = if r.hovered() {
        f.text_default
    } else {
        f.text_muted
    };
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        "Weitere Einstellungen …",
        schrift_mittel(12.5),
        farbe,
    );
    Icon::Einstellungen.malen(
        ui,
        Rect::from_center_size(pos2(rect.right() - 7.0, rect.center().y), vec2(14.0, 14.0)),
        farbe,
    );
    if bausteine::klickbar(r, true, "Einstellungen für Push-to-Talk").clicked() {
        a.push(Aktion::Oeffnen(Offen::Einstellungen(Reiter::PushToTalk)));
    }
    ui.add_space(4.0);
}

/// Hinweis, wenn Push-to-Talk an ist, das System es aber noch nicht erlaubt.
pub fn freigabe_hinweis(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    egui::Frame::new()
        .fill(bausteine::mit_alpha(f.warnung_normal, 0.10))
        .stroke(Stroke::new(thema::SIZE_RAND, bausteine::mit_alpha(f.warnung_normal, 0.25)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let neuanmeldung =
                m.plattform == Plattform::Linux && m.linux_freigabe == FreigabeStand::Neuanmeldung;
            let text = if m.plattform == Plattform::Mac {
                "macOS muss Tonfeder die Bedienungshilfen erlauben, damit Tasten erkannt und Text eingefügt werden."
            } else if neuanmeldung {
                "Bitte einmal ab- und wieder anmelden."
            } else {
                "Tonfeder braucht Lesezugriff auf Tastatur und Maus, um die Push-to-Talk-Taste zu erkennen. Dafür kommst du einmal in die Gruppe „input“ — danach ab- und wieder anmelden."
            };
            ui.horizontal_top(|ui| {
                Icon::Hinweis.malen(ui, Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(12.0, 12.0)), f.warnung_normal);
                ui.add_space(19.0);
                ui.add(egui::Label::new(egui::RichText::new(text).font(schrift(12.0)).color(f.text_muted)).wrap());
            });
            if m.plattform == Plattform::Mac {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Erlauben …", true).clicked() {
                        a.push(Aktion::FreigabeAnfragen);
                    }
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Neu starten", true)
                        .on_hover_text("macOS meldet eine neue Freigabe manchmal erst nach einem Neustart der App.")
                        .clicked()
                    {
                        a.push(Aktion::NeuStarten);
                    }
                });
            } else if !neuanmeldung {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Erlauben …", true).clicked() {
                        a.push(Aktion::FreigabeAnfragen);
                    }
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Wie bei den Bedienungshilfen auf dem Mac kann Tonfeder damit alle Tastendrücke lesen; es wertet nur die gewählte Taste aus.",
                        )
                        .font(schrift(11.0))
                        .color(f.text_faint),
                    )
                    .wrap(),
                );
                if m.plattform == Plattform::Linux && !m.einstellungen.linux_kurzbefehl {
                    ui.add_space(4.0);
                    if bausteine::textknopf(ui, f, "Ohne Freigabe: Kurzbefehl des Desktops nutzen", 11.5)
                        .on_hover_text("Die Taste vergibt dann dein Desktop (KDE, GNOME 48+). Halten funktioniert dort nicht überall zuverlässig.")
                        .clicked()
                    {
                        a.push(Aktion::LinuxKurzbefehl(true));
                    }
                }
            }
        });
}

/// Ein Problem mit der Aktion, die es behebt.
pub fn banner(ui: &mut Ui, f: &Farben, p: &Problem, a: &mut Vec<Aktion>) {
    if ui.available_width() < thema::SIZE_KOMPAKT {
        egui::Frame::new()
            .fill(f.akzent_sanft)
            .inner_margin(egui::Margin::same(thema::SPACE_2 as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(thema::SIZE_NAVIGATION)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(&p.text).wrap());
                    });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::splat(thema::SPACE_2);
                    if let Some(aktion) = p.aktion {
                        if knopf(ui, f, Knopfart::GeistKlein, None, aktion.titel(), true).clicked()
                        {
                            a.push(Aktion::ProblemLoesen(aktion));
                        }
                    }
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Ausblenden", true).clicked() {
                        a.push(Aktion::ProblemWeg);
                    }
                });
            });
        return;
    }
    ui.add_space(14.0);
    let breite = ui.available_width() - 56.0;
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        egui::Frame::new()
            .fill(f.akzent_sanft)
            .stroke(Stroke::new(
                thema::SIZE_RAND,
                bausteine::mit_alpha(f.akzent_normal, 0.25),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin {
                left: 12,
                right: 6,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(breite - 18.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    Icon::Hinweis.malen(ui, r, f.akzent_normal);
                    let rest = ui.available_width() - 150.0;
                    ui.add_sized(
                        vec2(rest.max(100.0), 0.0),
                        egui::Label::new(
                            egui::RichText::new(&p.text)
                                .font(schrift(12.5))
                                .color(f.text_default),
                        )
                        .wrap(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if iconknopf(ui, f, Icon::Schliessen, 11.0, "Ausblenden", false).clicked() {
                            a.push(Aktion::ProblemWeg);
                        }
                        if let Some(aktion) = p.aktion {
                            if knopf(ui, f, Knopfart::GeistKlein, None, aktion.titel(), true)
                                .clicked()
                            {
                                a.push(Aktion::ProblemLoesen(aktion));
                            }
                        }
                    });
                });
            });
    });
}
