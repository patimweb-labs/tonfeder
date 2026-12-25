//! Die kleine Anzeige beim Diktieren in eine andere App (Push-to-Talk).
//! Eigenes Fenster: ohne Rahmen, immer oben, mausdurchlässig und ohne
//! Fokus — die Ziel-App behält die Tastatur, sonst landet der Text hier.

use tonfeder_oberflaeche::bausteine;
use tonfeder_oberflaeche::egui::{self, pos2, vec2, CornerRadius, Rect, Stroke};
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, Thema};

use crate::modell::Modell;

const GROESSE: egui::Vec2 = egui::Vec2::new(400.0, 104.0);

/// Das Fenster der Anzeige. Es darf nie den Fokus bekommen.
fn fenster(ort: egui::Pos2) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("Tonfeder")
        .with_inner_size(GROESSE)
        .with_position(ort)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_active(false)
        // winit übergeht `active` unter X11; der Fensterverwalter gäbe der
        // Anzeige den Fokus. So verwaltet er sie nicht (anderswo ohne Wirkung).
        .with_override_redirect(true)
        .with_resizable(false)
        .with_taskbar(false)
}

pub fn zeichnen(ctx: &egui::Context, m: &Modell) {
    // Unten mittig auf dem Bildschirm, wie in der Swift-Fassung.
    let bildschirm = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(vec2(1440.0, 900.0));
    let ort = pos2(
        (bildschirm.x - GROESSE.x) / 2.0,
        bildschirm.y - 96.0 - GROESSE.y,
    );
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("hud"),
        fenster(ort),
        |ui, _| {
            // Die Anzeige ist immer dunkel, wie ein Systemhinweis.
            let f = Thema::Dunkel.farben();
            let r = ui.max_rect().shrink(4.0);
            let p = ui.painter();
            p.rect_filled(
                r,
                CornerRadius::same(18),
                bausteine::mit_alpha(f.bg_canvas, 0.94),
            );
            p.rect_stroke(
                r,
                CornerRadius::same(18),
                Stroke::new(thema::SIZE_RAND, f.border_strong),
                egui::StrokeKind::Inside,
            );
            // Pulsierender Punkt.
            let puls = ((m.zeit * std::f64::consts::PI / 0.7).sin() * 0.5 + 0.5) as f32;
            let c = pos2(r.left() + 16.0 + 13.0, r.top() + 14.0 + 13.0);
            let farbe = if m.erkennt {
                f.warnung_normal
            } else {
                f.akzent_normal
            };
            p.circle_filled(
                c,
                13.0 * (0.9 + 0.25 * puls),
                bausteine::mit_alpha(f.akzent_normal, 0.18 * (1.0 - 0.5 * puls)),
            );
            p.circle_filled(c, 5.0, farbe);
            let x = c.x + 13.0 + 12.0;
            let titel = if m.erkennt {
                "Wird eingefügt …"
            } else {
                "Hört zu — loslassen zum Einfügen"
            };
            p.text(
                pos2(x, r.top() + 16.0),
                egui::Align2::LEFT_TOP,
                titel,
                schrift_halbfett(11.0),
                f.text_muted,
            );
            let (text, farbe) = if m.transkript.is_empty() {
                ("Sprich einfach los.".to_string(), f.text_faint)
            } else {
                (m.transkript.clone(), f.text_default)
            };
            let mut job =
                egui::text::LayoutJob::simple(text, schrift(14.0), farbe, r.right() - x - 16.0);
            job.wrap.max_rows = 2;
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(x, r.top() + 36.0), g, farbe);
            let _ = Rect::NOTHING;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn die_anzeige_nimmt_nie_den_fokus() {
        let f = fenster(pos2(0.0, 0.0));
        assert_eq!(f.active, Some(false));
        assert_eq!(f.override_redirect, Some(true));
    }
}
