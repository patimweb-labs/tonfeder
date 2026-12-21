//! `zeichnen(modell) → Aktionen`. Keine Logik, kein Zustand außerhalb des
//! Modells (AGENTS.md §2.1–2.4).

mod einfuehrung;
mod einstellungen;
mod gespraeche;
mod hud;
mod kompakt;
mod kopf;
mod mithoeren;
mod rekorder;
mod seitenleiste;
mod transkript;
pub mod wahl;

use tonfeder_oberflaeche::egui::{self, vec2, CornerRadius, Margin, Stroke};
use tonfeder_oberflaeche::thema::{self, Farben};

use crate::aktion::Aktion;
use crate::modell::{Bereich, Bildschirm, Modell, Offen};

pub fn zeichnen(wurzel: &mut egui::Ui, m: &Modell, f: &Farben) -> Vec<Aktion> {
    let mut a = Vec::new();
    let ctx = wurzel.ctx().clone();
    let ctx = &ctx;
    if wurzel.available_width() < thema::SIZE_DESKTOP {
        kompakt::navigation(wurzel, m, f, &mut a);
    } else {
        egui::Panel::left("seitenleiste")
            .exact_size(thema::SIZE_SEITENLEISTE)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(f.bg_canvas)
                    .inner_margin(Margin::ZERO),
            )
            .show(wurzel, |ui| {
                seitenleiste::zeichnen(ui, m, f, &mut a);
                // Trennlinie rechts.
                let r = ui.max_rect();
                ui.painter().vline(
                    r.right() - 0.5,
                    r.y_range(),
                    Stroke::new(thema::SIZE_RAND, f.border_subtle),
                );
            });
    }
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(f.bg_panel)
                .inner_margin(Margin::ZERO),
        )
        .show(wurzel, |ui| {
            let ganz = ui.max_rect();
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if ui.available_height() >= thema::SIZE_MINIMUM || m.plattform.eigene_fensterknoepfe() {
                kopf::zeichnen(ui, m, f, &mut a);
            }
            if let Some(p) = &m.problem {
                kopf::banner(ui, f, p, &mut a);
            }
            match m.bildschirm() {
                _ if m.bereich == Bereich::Gespraeche => gespraeche::zeichnen(ui, m, f, &mut a),
                Bildschirm::KeinModell | Bildschirm::Vorbereiten
                    if m.bereich == Bereich::Mithoeren && !m.mithoeren.mitschrift.ist_leer() =>
                {
                    mithoeren::zeichnen(ui, m, f, &mut a)
                }
                Bildschirm::KeinModell | Bildschirm::Vorbereiten => {
                    einfuehrung::zeichnen(ui, m, f, &mut a)
                }
                _ if m.bereich == Bereich::Mithoeren => mithoeren::zeichnen(ui, m, f, &mut a),
                _ => {
                    rekorder::zeichnen(ui, m, f, &mut a);
                    transkript::zeichnen(ui, m, f, &mut a);
                }
            }
            if let Some(h) = &m.hinweis {
                hinweis(ui, f, ganz, h);
            }
        });
    if m.hud {
        hud::zeichnen(ctx, m);
    }
    if let Offen::Einstellungen(reiter) = m.offen {
        einstellungen::zeichnen(ctx, m, f, reiter, &mut a);
    }
    match m.offen {
        Offen::Chronik => kompakt::chronik(ctx, m, f, &mut a),
        Offen::VerlaufLeeren => bestaetigen(
            ctx,
            f,
            "Alle Diktate löschen?",
            "Mitschriften und gespeicherte Audiodateien bleiben erhalten.",
            "Diktate löschen",
            Aktion::VerlaufLeeren,
            &mut a,
        ),
        Offen::ModellLoeschen(id) => {
            let titel = tonfeder_domain::katalog::finden(m.motor, id)
                .map(|x| x.titel)
                .unwrap_or(id);
            bestaetigen(
                ctx,
                f,
                &format!("{titel} löschen?"),
                "Du kannst das Modell jederzeit wieder laden.",
                "Löschen",
                Aktion::ModellLoeschen(id),
                &mut a,
            )
        }
        Offen::Teilnehmer => gespraeche::teilnehmer(ctx, m, f, &mut a),
        Offen::MitschriftLoeschen => bestaetigen(
            ctx,
            f,
            "Diese Mitschrift löschen?",
            "Der mitgeschriebene Text ist danach weg.",
            "Löschen",
            Aktion::MitschriftLoeschen,
            &mut a,
        ),
        Offen::GespraechLoeschen => bestaetigen(
            ctx,
            f,
            "Dieses Gespräch löschen?",
            "Der mitgeschriebene Text ist danach weg.",
            "Löschen",
            Aktion::GespraechLoeschen,
            &mut a,
        ),
        _ => {}
    }
    a
}

/// Kurze Bestätigung unten rechts („In die Zwischenablage kopiert“).
fn hinweis(ui: &egui::Ui, f: &Farben, flaeche: egui::Rect, text: &str) {
    use tonfeder_oberflaeche::icons::Icon;
    let g = ui.painter().layout(
        text.to_string(),
        thema::schrift_mittel(thema::FONT_SIZE_MD),
        f.text_default,
        (flaeche.width() - thema::SIZE_AUFNAHMEKNOPF).max(thema::SIZE_TOUCH),
    );
    let groesse = vec2(
        14.0 + 13.0 + 7.0 + g.size().x + 14.0,
        (g.size().y + thema::SPACE_3).max(thema::SIZE_KNOPF),
    );
    let rand = if flaeche.width() < thema::SIZE_DESKTOP {
        vec2(thema::SPACE_4, thema::SIZE_NAVIGATION + thema::SPACE_3)
    } else {
        vec2(thema::SPACE_7, thema::SPACE_6)
    };
    let rect = egui::Rect::from_min_size(flaeche.max - groesse - rand, groesse);
    let p = ui.painter();
    p.rect_filled(
        rect.translate(vec2(0.0, 4.0)).expand(2.0),
        CornerRadius::same(255),
        f.border_subtle,
    );
    p.rect_filled(rect, CornerRadius::same(255), f.bg_raised);
    p.rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        egui::StrokeKind::Inside,
    );
    Icon::Erledigt.malen(
        ui,
        egui::Rect::from_center_size(
            egui::pos2(rect.left() + 20.5, rect.center().y),
            vec2(13.0, 13.0),
        ),
        f.ok_normal,
    );
    p.galley(
        egui::pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0),
        g,
        f.text_default,
    );
}

/// Modaler Bestätigungsdialog.
fn bestaetigen(
    ctx: &egui::Context,
    f: &Farben,
    titel: &str,
    text: &str,
    los: &str,
    aktion: Aktion,
    a: &mut Vec<Aktion>,
) {
    use tonfeder_oberflaeche::bausteine::{knopf, Knopfart};
    let modal = egui::Modal::new(egui::Id::unique("bestaetigen"))
        .backdrop_color(egui::Color32::from_black_alpha(60))
        .frame(
            egui::Frame::new()
                .fill(f.bg_raised)
                .stroke(Stroke::new(thema::SIZE_RAND, f.border_strong))
                .corner_radius(CornerRadius::same(thema::RADIUS_KARTE as u8))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(thema::SIZE_MINIMUM.min(ctx.content_rect().width() - thema::SPACE_7 * 2.));
            ui.label(
                egui::RichText::new(titel)
                    .font(thema::schrift_halbfett(thema::FONT_SIZE_XL))
                    .color(f.text_default),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(text)
                    .font(thema::schrift(thema::FONT_SIZE_MD))
                    .color(f.text_muted),
            );
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if knopf(ui, f, Knopfart::Haupt, None, los, true).clicked() {
                    a.push(aktion.clone());
                    a.push(Aktion::Schliessen);
                }
                if knopf(ui, f, Knopfart::Geist, None, "Abbrechen", true).clicked() {
                    a.push(Aktion::Schliessen);
                }
            });
        });
    if modal.should_close() && !a.contains(&Aktion::Schliessen) {
        a.push(Aktion::Schliessen);
    }
}

fn export(ui: &mut egui::Ui, f: &Farben, aktiv: bool, a: &mut Vec<Aktion>) {
    use tonfeder_domain::export::Format;
    use tonfeder_oberflaeche::{
        bausteine::{knopf, menuezeile, Knopfart},
        icons::Icon,
    };
    let r = knopf(
        ui,
        f,
        Knopfart::Geist,
        (ui.ctx().content_rect().width() >= thema::SIZE_KOMPAKT).then_some(Icon::Sichern),
        if ui.ctx().content_rect().width() < thema::SIZE_KOMPAKT {
            "Export"
        } else {
            "Exportieren …"
        },
        aktiv,
    );
    if aktiv {
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(thema::SIZE_SEITENLEISTE);
            for (name, format) in [
                ("Text (.txt)", Format::Text),
                ("Markdown (.md)", Format::Markdown),
                ("Untertitel (.srt)", Format::Srt),
            ] {
                if menuezeile(ui, f, name, None, false, true).clicked() {
                    a.push(Aktion::Sichern(format));
                    ui.close();
                }
            }
        });
    }
}
