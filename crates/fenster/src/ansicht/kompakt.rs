//! Navigation bei wenig Platz. Der Verlauf öffnet als eigenes Blatt.
use super::*;
use tonfeder_oberflaeche::{bausteine, icons::Icon};

pub(super) fn navigation(wurzel: &mut egui::Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    egui::Panel::bottom("navigation")
        .exact_size(thema::SIZE_NAVIGATION)
        .resizable(false)
        .frame(egui::Frame::new().fill(f.bg_canvas))
        .show(wurzel, |ui| {
            let eintraege = [
                (
                    "Diktieren",
                    Icon::Mikrofon,
                    Aktion::BereichWaehlen(Bereich::Diktate),
                    m.bereich == Bereich::Diktate,
                ),
                (
                    "Mitschrift",
                    Icon::Personen,
                    Aktion::GespraechNeu,
                    m.bereich != Bereich::Diktate,
                ),
                (
                    "Verlauf",
                    Icon::Ordner,
                    Aktion::Oeffnen(Offen::Chronik),
                    false,
                ),
                (
                    "Einstellungen",
                    Icon::Einstellungen,
                    Aktion::Oeffnen(Offen::Einstellungen(Default::default())),
                    false,
                ),
            ];
            let breite = ui.available_width() / eintraege.len() as f32;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for (name, icon, aktion, gewaehlt) in eintraege {
                    let aktiv = !m.beschaeftigt() || matches!(aktion, Aktion::Oeffnen(_));
                    let (r, antwort) = ui.allocate_exact_size(
                        vec2(breite, thema::SIZE_NAVIGATION),
                        if aktiv {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        },
                    );
                    let farbe = if gewaehlt {
                        f.akzent_normal
                    } else if aktiv {
                        f.text_muted
                    } else {
                        f.text_faint
                    };
                    if gewaehlt || antwort.hovered() {
                        ui.painter().rect_filled(
                            r.shrink(thema::SPACE_1),
                            thema::RADIUS_KARTE,
                            f.bg_hover,
                        );
                    }
                    icon.malen(
                        ui,
                        egui::Rect::from_center_size(
                            r.center() - vec2(0., thema::SPACE_2),
                            egui::Vec2::splat(thema::SPACE_5),
                        ),
                        farbe,
                    );
                    ui.painter().text(
                        r.center() + vec2(0., thema::SPACE_3),
                        egui::Align2::CENTER_CENTER,
                        name,
                        thema::schrift_mittel(thema::FONT_SIZE_XS),
                        farbe,
                    );
                    if bausteine::klickbar(antwort, aktiv, name).clicked() {
                        a.push(aktion);
                    }
                }
            });
        });
}

pub(super) fn chronik(ctx: &egui::Context, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let modal = egui::Modal::new(egui::Id::unique("chronik"))
        .frame(
            egui::Frame::new()
                .fill(f.bg_canvas)
                .corner_radius(thema::RADIUS_PAPIER)
                .inner_margin(Margin::same(thema::SPACE_2 as i8)),
        )
        .show(ctx, |ui| {
            ui.set_width(
                (ctx.content_rect().width() - thema::SPACE_4 * 2.).min(thema::SIZE_CHRONIK),
            );
            ui.set_height(ctx.content_rect().height() - thema::SIZE_NAVIGATION * 2.);
            ui.horizontal(|ui| {
                if bausteine::knopf(ui, f, bausteine::Knopfart::Geist, None, "Schließen", true)
                    .clicked()
                {
                    a.push(Aktion::Schliessen);
                }
            });
            super::seitenleiste::verlauf_liste(ui, m, f, a);
        });
    if modal.should_close()
        || a.iter().any(|x| {
            matches!(
                x,
                Aktion::VerlaufWaehlen(_)
                    | Aktion::GespraechOeffnen(_)
                    | Aktion::MitschriftOeffnen(_)
            )
        })
    {
        a.push(Aktion::Schliessen);
    }
}
