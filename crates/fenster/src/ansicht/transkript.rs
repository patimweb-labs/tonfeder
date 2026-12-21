//! Das Transkript: Kopf mit Statistik, Papier, Knöpfe.

use tonfeder_oberflaeche::bausteine::{self, drehen, knopf, schimmer, statchip, Knopfart};
use tonfeder_oberflaeche::egui::{self, pos2, vec2, CornerRadius, Rect, Sense, Stroke, Ui};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, Farben};

use crate::aktion::Aktion;
use crate::modell::Modell;

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let ganz = ui.available_rect_before_wrap();
    let schmal =
        ganz.width() < thema::SIZE_KOMPAKT || ganz.height() < thema::SIZE_AUFNAHMEKNOPF * 2.;
    let innen = if schmal {
        ganz.shrink(thema::SPACE_3)
    } else {
        Rect::from_min_max(ganz.min + vec2(36.0, 22.0), ganz.max - vec2(36.0, 22.0))
    };
    let mut u = ui.new_child(egui::UiBuilder::new().max_rect(innen));
    u.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let u = &mut u;

    // Kopfzeile.
    u.horizontal(|ui| {
        ui.set_height(22.0);
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
        bausteine::ueberschrift(ui, f, "TRANSKRIPT");
        if schmal && !m.beschaeftigt() && !m.bearbeiten {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if bausteine::textknopf(ui, f, "Audiodatei öffnen", thema::FONT_SIZE_MD).clicked()
                {
                    a.push(Aktion::DateiWaehlen);
                }
            });
        }
        if m.live {
            let (p, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
            bausteine::punkt(ui, p.center(), 6.0, f.akzent_normal, false);
            ui.add_space(-5.0);
            ui.label(bausteine::gesperrt(
                "LIVE",
                schrift_halbfett(11.0),
                f.akzent_normal,
                0.8,
            ));
        }
        if m.bearbeiten && !schmal {
            ui.label(
                egui::RichText::new("· Bearbeiten — Änderungen landen im Verlauf")
                    .font(schrift(11.0))
                    .color(f.text_faint),
            );
        }
        if let Some(s) = m
            .statistik
            .as_ref()
            .filter(|_| !schmal && !m.erkennt && !m.bearbeiten && !m.live)
        {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                statchip(
                    ui,
                    f,
                    &format!("{}× Echtzeit", s.faktor.round() as i64),
                    true,
                );
                if s.dekodier_ms > 0.0 {
                    statchip(
                        ui,
                        f,
                        &format!("{} ms", s.dekodier_ms.round() as i64),
                        false,
                    );
                }
                statchip(
                    ui,
                    f,
                    &format!("{} s Audio", format!("{:.1}", s.audio_s).replace('.', ",")),
                    false,
                );
            });
        }
    });
    u.add_space(14.0);

    // Papier.
    let knopf_hoehe = if schmal || ui.ctx().content_rect().width() < thema::SIZE_DESKTOP {
        thema::SIZE_TOUCH
    } else {
        thema::SIZE_KNOPF
    };
    let papier_h = (u.available_height() - 14.0 - knopf_hoehe).max(thema::SIZE_TOUCH);
    let (papier, _) = u.allocate_exact_size(vec2(u.available_width(), papier_h), Sense::hover());
    let hervor = m.bearbeiten || m.ziehen;
    let ecke = CornerRadius::same(thema::RADIUS_PAPIER as u8);
    u.painter().rect_filled(
        papier.translate(vec2(0.0, 1.0)),
        ecke,
        bausteine::mit_alpha(f.border_subtle, 0.5),
    );
    u.painter().rect_filled(papier, ecke, f.bg_raised);
    if hervor {
        u.painter().rect_stroke(
            papier.expand(2.5),
            CornerRadius::same(thema::RADIUS_PAPIER as u8 + 2),
            Stroke::new(5.0, f.akzent_sanft),
            egui::StrokeKind::Middle,
        );
    }
    u.painter().rect_stroke(
        papier,
        ecke,
        Stroke::new(
            if hervor { 1.5 } else { 1.0 },
            if hervor {
                f.akzent_normal
            } else {
                f.border_subtle
            },
        ),
        egui::StrokeKind::Inside,
    );
    let text_rect = if schmal {
        papier.shrink(thema::SPACE_3)
    } else {
        papier.shrink2(vec2(26.0, 22.0))
    };
    let mut pu = u.new_child(egui::UiBuilder::new().max_rect(text_rect));
    if m.erkennt && m.transkript.is_empty() {
        gerippe(&mut pu, m, f);
    } else if m.transkript.is_empty() {
        if papier.height() < thema::SIZE_AUFNAHMEKNOPF + thema::SPACE_7 {
            pu.centered_and_justified(|ui| ui.label("Sprich einfach los."));
        } else {
            leer(&mut pu, f, papier);
        }
    } else if m.bearbeiten {
        let mut text = m.transkript.clone();
        let r = pu.add_sized(
            text_rect.size(),
            egui::TextEdit::multiline(&mut text)
                .font(thema::schrift(thema::FONT_SIZE_TEXT))
                .text_color(f.text_default)
                .frame(egui::Frame::NONE)
                .desired_width(text_rect.width()),
        );
        if r.changed() {
            a.push(Aktion::TranskriptGeaendert(text));
        }
    } else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(m.live)
            .show(&mut pu, |ui| {
                let mut job = egui::text::LayoutJob::default();
                let format = egui::TextFormat {
                    font_id: thema::schrift(thema::FONT_SIZE_TEXT),
                    color: f.text_default,
                    line_height: Some(thema::FONT_SIZE_TEXT + 12.0),
                    ..Default::default()
                };
                job.append(&m.transkript, 0.0, format);
                job.wrap.max_width = ui.available_width();
                let antwort = ui.add(egui::Label::new(job).selectable(!m.live));
                if m.live {
                    // Blinkende Akzent-Schreibmarke am Ende des Textes.
                    let galley = ui.painter().layout_job({
                        let mut j = egui::text::LayoutJob::default();
                        j.append(
                            &m.transkript,
                            0.0,
                            egui::TextFormat {
                                font_id: thema::schrift(thema::FONT_SIZE_TEXT),
                                line_height: Some(thema::FONT_SIZE_TEXT + 12.0),
                                ..Default::default()
                            },
                        );
                        j.wrap.max_width = antwort.rect.width().max(ui.available_width());
                        j
                    });
                    if (m.zeit / 0.55) as i64 % 2 == 0 {
                        if let Some(zeile) = galley.rows.last() {
                            let r = zeile.rect();
                            let x = antwort.rect.left() + r.right() + 2.0;
                            let y = antwort.rect.top() + r.center().y;
                            ui.painter().rect_filled(
                                Rect::from_center_size(pos2(x + 5.0, y), vec2(10.0, 24.0)),
                                CornerRadius::same(1),
                                f.akzent_normal,
                            );
                        }
                    }
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                }
            });
    }
    if m.ziehen {
        u.painter()
            .rect_filled(papier, ecke, bausteine::mit_alpha(f.bg_raised, 0.92));
        Icon::Datei.malen(
            u,
            Rect::from_center_size(papier.center() - vec2(0.0, 16.0), vec2(26.0, 26.0)),
            f.akzent_normal,
        );
        u.painter().text(
            papier.center() + vec2(0.0, 16.0),
            egui::Align2::CENTER_CENTER,
            "Loslassen zum Transkribieren",
            thema::schrift_mittel(14.0),
            f.text_default,
        );
    }

    // Knöpfe.
    u.add_space(14.0);
    u.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        let da = !m.transkript.is_empty() && !m.live;
        if knopf(
            ui,
            f,
            Knopfart::Haupt,
            (!schmal).then_some(Icon::Kopieren),
            "Kopieren",
            da,
        )
        .clicked()
        {
            a.push(Aktion::Kopieren);
        }
        super::export(ui, f, da, a);
        let (icon, text) = if m.bearbeiten {
            (Icon::Haken, "Fertig")
        } else {
            (Icon::Bearbeiten, "Bearbeiten")
        };
        if knopf(
            ui,
            f,
            Knopfart::Geist,
            (!schmal).then_some(icon),
            text,
            da && !m.erkennt,
        )
        .clicked()
        {
            a.push(Aktion::BearbeitenUmschalten);
        }
    });
}

fn leer(ui: &mut Ui, f: &Farben, papier: Rect) {
    let c = papier.center();
    let feld = Rect::from_center_size(c - vec2(0.0, 40.0), vec2(46.0, 46.0));
    // Gestrichelter Rahmen.
    let ecken = [
        feld.left_top(),
        feld.right_top(),
        feld.right_bottom(),
        feld.left_bottom(),
        feld.left_top(),
    ];
    let punkte: Vec<_> = ecken.to_vec();
    ui.painter().add(egui::Shape::dashed_line(
        &punkte,
        Stroke::new(1.5, f.border_strong),
        4.0,
        3.0,
    ));
    Icon::Laden.malen(ui, feld.shrink(14.0), f.text_faint);
    ui.painter().text(
        c + vec2(0.0, 6.0),
        egui::Align2::CENTER_CENTER,
        "Sprich einfach los.",
        thema::schrift(26.0),
        f.text_muted,
    );
    ui.painter().text(
        c + vec2(0.0, 34.0),
        egui::Align2::CENTER_CENTER,
        "Oder zieh eine Audiodatei hierher.",
        schrift(13.0),
        f.text_faint,
    );
}

fn gerippe(ui: &mut Ui, m: &Modell, f: &Farben) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        drehen(ui, r.center(), 6.0, f.akzent_normal, m.zeit);
        ui.add_space(8.0);
        let ort = if m.modell().motor == tonfeder_domain::katalog::Motor::Phonon {
            "auf der Neural Engine"
        } else {
            "auf der CPU"
        };
        ui.label(
            egui::RichText::new(format!("Dekodiere {ort} …"))
                .font(schrift(12.0))
                .color(f.text_faint),
        );
    });
    ui.add_space(14.0);
    for (i, w) in [1.0, 0.92, 0.76, 0.54].into_iter().enumerate() {
        if i > 0 {
            ui.add_space(16.0);
        }
        schimmer(ui, f, w, m.zeit);
    }
}
