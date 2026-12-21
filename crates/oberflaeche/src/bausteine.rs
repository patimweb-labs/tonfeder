//! Bausteine des Tonfeder-Fensters — dieselben Formen und Maße wie die
//! Swift-Fassung (`Components.swift`). Farben kommen nur aus `Farben`, Maße aus
//! den Tokens; jeder klickbare Baustein setzt die Hand und einen Namen für
//! Bildschirmleser.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Response, Role,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};

use crate::icons::Icon;
use crate::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben};

fn knopf_info(r: &Response, aktiv: bool, name: &str) {
    let name = name.to_string();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, aktiv, &name));
}

/// Hand und Name auf einem klickbaren Bereich.
pub fn klickbar(r: Response, aktiv: bool, name: &str) -> Response {
    knopf_info(&r, aktiv, name);
    if aktiv {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

pub fn mit_alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

/// Text mit Laufweite (für die Versalien-Überschriften „VERLAUF“ u. ä.).
pub fn gesperrt(text: &str, font: FontId, farbe: Color32, laufweite: f32) -> LayoutJob {
    LayoutJob::single_section(
        text.to_string(),
        TextFormat {
            font_id: font,
            color: farbe,
            extra_letter_spacing: laufweite,
            ..Default::default()
        },
    )
}

/// „VERLAUF“, „TRANSKRIPT“, „MODELL“ …
pub fn ueberschrift(ui: &mut Ui, f: &Farben, text: &str) -> Response {
    let job = gesperrt(
        text,
        schrift_halbfett(thema::FONT_SIZE_XS),
        f.text_faint,
        0.9,
    );
    ui.label(job)
}

pub fn punkt(ui: &Ui, mitte: Pos2, durchmesser: f32, farbe: Color32, schein: bool) {
    if schein {
        ui.painter()
            .circle_filled(mitte, durchmesser * 0.5 + 2.0, mit_alpha(farbe, 0.25));
    }
    ui.painter().circle_filled(mitte, durchmesser * 0.5, farbe);
}

/// Galley + Maß für einen einzeiligen Text.
fn text_mass(ui: &Ui, text: &str, font: FontId, farbe: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(text.to_string(), font, farbe)
}

// MARK: Pille im Kopf

/// Pille im Kopf (TitlePill): Punkt, Icon, Text, Kapsel mit Rand.
pub fn pille(
    ui: &mut Ui,
    f: &Farben,
    punkt_farbe: Option<Color32>,
    icon: Option<Icon>,
    text: &str,
) -> Response {
    let galley = text_mass(ui, text, schrift_mittel(thema::FONT_SIZE_SM), f.text_muted);
    let mut breite = 20.0 + galley.size().x;
    if punkt_farbe.is_some() {
        breite += 7.0 + 7.0;
    }
    if icon.is_some() {
        breite += 13.0 + 7.0;
    }
    let (rect, r) = ui.allocate_exact_size(vec2(breite, thema::SIZE_PILLE), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(255), f.bg_raised);
    p.rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 10.0;
    if let Some(c) = punkt_farbe {
        punkt(ui, pos2(x + 3.5, rect.center().y), 7.0, c, true);
        x += 14.0;
    }
    if let Some(i) = icon {
        i.malen(
            ui,
            Rect::from_center_size(pos2(x + 6.5, rect.center().y), vec2(13.0, 13.0)),
            f.text_default,
        );
        x += 20.0;
    }
    ui.painter().galley(
        pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        f.text_muted,
    );
    klickbar(r, true, text)
}

// MARK: Chip unter der Welle

/// Chip: Icon, Text, optional ein leiser Zusatz („6,7 % WER“).
pub fn chip(
    ui: &mut Ui,
    f: &Farben,
    icon: Icon,
    text: &str,
    zusatz: Option<&str>,
    warnung: bool,
    klick: bool,
) -> Response {
    let haupt = text_mass(
        ui,
        text,
        schrift_mittel(thema::FONT_SIZE_SM),
        if warnung {
            f.akzent_normal
        } else {
            f.text_default
        },
    );
    let neben = zusatz.map(|z| text_mass(ui, z, schrift(11.0), f.text_faint));
    let breite = 10.0
        + 12.0
        + 6.0
        + haupt.size().x
        + neben.as_ref().map_or(0.0, |g| 6.0 + g.size().x)
        + 10.0;
    let sense = if klick {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(breite, thema::SIZE_CHIP), sense);
    let p = ui.painter();
    let flaeche = if klick && r.hovered() {
        f.bg_raised
    } else {
        f.bg_hover
    };
    p.rect_filled(rect, CornerRadius::same(255), flaeche);
    p.rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 10.0;
    icon.malen(
        ui,
        Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(12.0, 12.0)),
        f.text_muted,
    );
    x += 18.0;
    let y = rect.center().y - haupt.size().y / 2.0;
    let hb = haupt.size().x;
    ui.painter().galley(pos2(x, y), haupt, f.text_default);
    if let Some(g) = neben {
        ui.painter().galley(
            pos2(x + hb + 6.0, rect.center().y - g.size().y / 2.0),
            g,
            f.text_faint,
        );
    }
    if klick {
        klickbar(r, true, text)
    } else {
        r
    }
}

/// Tastenkappe („Leertaste“, „⌘R“).
pub fn taste(ui: &mut Ui, f: &Farben, text: &str) -> Response {
    let g = text_mass(ui, text, schrift(11.0), f.text_muted);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), f.bg_hover);
    p.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        StrokeKind::Inside,
    );
    p.galley(rect.center() - g.size() / 2.0, g, f.text_muted);
    r
}

// MARK: Knöpfe

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knopfart {
    /// Dunkle Fläche, helle Schrift (Kopieren, Modell laden).
    Haupt,
    /// Fläche mit Rand (Sichern, Bearbeiten).
    Geist,
    /// Klein mit Rand (Banner, Hinweise).
    GeistKlein,
    /// Groß und dunkel (Einführung).
    HauptGross,
}

pub fn knopf(
    ui: &mut Ui,
    f: &Farben,
    art: Knopfart,
    icon: Option<Icon>,
    text: &str,
    aktiv: bool,
) -> Response {
    let (groesse, px, py, ecke) = match art {
        Knopfart::Haupt | Knopfart::Geist => (thema::FONT_SIZE_MD, 13.0, 8.0, 9),
        Knopfart::GeistKlein => (thema::FONT_SIZE_SM, 10.0, 5.0, 7),
        Knopfart::HauptGross => (thema::FONT_SIZE_LG, 20.0, 12.0, 11),
    };
    let haupt = matches!(art, Knopfart::Haupt | Knopfart::HauptGross);
    let schriftfarbe = if haupt {
        f.text_on_accent
    } else {
        f.text_default
    };
    let g = text_mass(ui, text, schrift_mittel(groesse), schriftfarbe);
    let icon_b = if icon.is_some() { groesse + 6.0 } else { 0.0 };
    let mobil = ui.ctx().content_rect().width() < thema::SIZE_DESKTOP;
    let px = if mobil { thema::SPACE_2 } else { px };
    let groesse_k = vec2(
        px * 2.0 + icon_b + g.size().x,
        (py * 2.0 + g.size().y.max(groesse + 2.0)).max(if mobil { thema::SIZE_TOUCH } else { 0. }),
    );
    let sense = if aktiv {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(groesse_k, sense);
    let gedrueckt = r.is_pointer_button_down_on();
    let alpha = if !aktiv {
        0.4
    } else if gedrueckt && haupt {
        0.8
    } else {
        1.0
    };
    let p = ui.painter();
    let ecke = CornerRadius::same(ecke);
    if haupt {
        p.rect_filled(rect, ecke, mit_alpha(f.haupt_normal, alpha));
    } else {
        let flaeche = if gedrueckt || (aktiv && r.hovered()) {
            f.bg_hover
        } else {
            f.bg_raised
        };
        p.rect_filled(rect, ecke, mit_alpha(flaeche, alpha));
        p.rect_stroke(
            rect,
            ecke,
            Stroke::new(thema::SIZE_RAND, mit_alpha(f.border_strong, alpha)),
            StrokeKind::Inside,
        );
    }
    let mut x = rect.left() + px;
    if let Some(i) = icon {
        i.malen(
            ui,
            Rect::from_center_size(
                pos2(x + groesse / 2.0, rect.center().y),
                vec2(groesse + 1.0, groesse + 1.0),
            ),
            mit_alpha(schriftfarbe, alpha),
        );
        x += icon_b;
    }
    ui.painter().galley(
        pos2(x, rect.center().y - g.size().y / 2.0),
        g,
        mit_alpha(schriftfarbe, alpha),
    );
    klickbar(r, aktiv, text)
}

/// Schlichter Textknopf („Abbrechen“, „Verwalten …“).
pub fn textknopf(ui: &mut Ui, f: &Farben, text: &str, groesse: f32) -> Response {
    let g = text_mass(ui, text, schrift_mittel(groesse), f.text_muted);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(0.0, 4.0), Sense::click());
    let farbe = if r.hovered() {
        f.text_default
    } else {
        f.text_muted
    };
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - g.size().y / 2.0),
        g,
        farbe,
    );
    klickbar(r, true, text)
}

/// Rundes Icon-Feld (Schließen im Banner, Papierkorb im Verlauf).
pub fn iconknopf(
    ui: &mut Ui,
    f: &Farben,
    icon: Icon,
    groesse: f32,
    name: &str,
    gefahr: bool,
) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let farbe = if r.hovered() && gefahr {
        f.akzent_normal
    } else if r.hovered() {
        f.text_default
    } else {
        f.text_faint
    };
    icon.malen(
        ui,
        Rect::from_center_size(rect.center(), vec2(groesse, groesse)),
        farbe,
    );
    klickbar(r, true, name).on_hover_text(name)
}

// MARK: Kleinteile

pub fn abzeichen(ui: &mut Ui, text: &str, farbe: Color32, flaeche: Color32) -> Response {
    let g = text_mass(ui, text, schrift_halbfett(10.0), farbe);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(12.0, 3.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(255), flaeche);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, farbe);
    r
}

pub fn statchip(ui: &mut Ui, f: &Farben, text: &str, heiss: bool) -> Response {
    let farbe = if heiss { f.ok_normal } else { f.text_muted };
    let g = text_mass(ui, text, schrift(11.0), farbe);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(16.0, 6.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(6),
        if heiss { f.ok_sanft } else { f.bg_hover },
    );
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, farbe);
    r
}

pub fn fortschritt(ui: &mut Ui, f: &Farben, anteil: f32, breite: f32, hoehe: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(breite, hoehe), Sense::hover());
    let ecke = CornerRadius::same(255);
    ui.painter().rect_filled(rect, ecke, f.bg_hover);
    ui.painter().rect_stroke(
        rect,
        ecke,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        StrokeKind::Inside,
    );
    let w = (anteil.clamp(0.0, 1.0) * rect.width()).max(hoehe);
    let voll = Rect::from_min_size(rect.min, vec2(w, hoehe));
    // Geglättete Grundform in der Endfarbe, darüber der Verlauf leicht eingezogen.
    ui.painter().rect_filled(voll, ecke, f.akzent_normal);
    verlauf_waagerecht(
        ui,
        voll.shrink(0.5),
        f.akzent_hell,
        f.akzent_normal,
        (hoehe / 2.0 - 0.5).max(0.5),
    );
    r
}

/// Waagerechter Farbverlauf in einer Kapsel.
fn verlauf_waagerecht(ui: &Ui, rect: Rect, links: Color32, rechts: Color32, radius: f32) {
    let mut m = Mesh::default();
    let schritte = 12;
    // Kapsel als Polygon mit Farbe nach x.
    let mut punkte = Vec::new();
    for i in 0..=schritte {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / schritte as f32;
        punkte.push(pos2(
            rect.left() + radius + radius * a.cos(),
            rect.center().y - radius * a.sin(),
        ));
    }
    for i in 0..=schritte {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / schritte as f32;
        punkte.push(pos2(
            rect.right() - radius + radius * a.cos(),
            rect.center().y - radius * a.sin(),
        ));
    }
    let farbe = |p: Pos2| {
        let t = ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        mischen(links, rechts, t)
    };
    let c = rect.center();
    m.vertices.push(Vertex {
        pos: c,
        uv: WHITE_UV,
        color: farbe(c),
    });
    for p in &punkte {
        m.vertices.push(Vertex {
            pos: *p,
            uv: WHITE_UV,
            color: farbe(*p),
        });
    }
    let n = punkte.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    ui.painter().add(Shape::mesh(m));
}

pub fn mischen(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

/// Ein-Aus-Schalter im Stil von macOS (klein).
pub fn schalter(ui: &mut Ui, f: &Farben, an: &mut bool, aktiv: bool, name: &str) -> Response {
    let groesse = vec2(32.0, 18.0);
    let (feld, mut r) = ui.allocate_exact_size(
        if ui.ctx().content_rect().width() < thema::SIZE_DESKTOP {
            egui::Vec2::splat(thema::SIZE_TOUCH)
        } else {
            groesse
        },
        if aktiv {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let rect = Rect::from_center_size(feld.center(), groesse);
    if r.clicked() {
        *an = !*an;
        r.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(r.id, *an, 0.12);
    let alpha = if aktiv { 1.0 } else { 0.4 };
    let spur = mischen(f.border_strong, f.akzent_normal, t);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(255), mit_alpha(spur, alpha));
    let x = rect.left() + 9.0 + t * (rect.width() - 18.0);
    ui.painter().circle_filled(
        pos2(x, rect.center().y + 0.5),
        7.5,
        mit_alpha(Color32::from_black_alpha(30), alpha),
    );
    ui.painter().circle_filled(
        pos2(x, rect.center().y),
        7.0,
        mit_alpha(f.bg_raised, alpha.max(0.8)),
    );
    r.widget_info(|| WidgetInfo::selected(Role::Switch, aktiv, *an, name));
    if aktiv {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Auswahlkreis (Radio) der Modellwahl.
pub fn radio(ui: &Ui, mitte: Pos2, gewaehlt: bool, f: &Farben) {
    ui.painter().circle_stroke(
        mitte,
        7.25,
        Stroke::new(
            1.5,
            if gewaehlt {
                f.akzent_normal
            } else {
                f.border_strong
            },
        ),
    );
    if gewaehlt {
        ui.painter().circle_filled(mitte, 4.0, f.akzent_normal);
    }
}

pub fn drehen(ui: &Ui, mitte: Pos2, radius: f32, farbe: Color32, zeit: f64) {
    let start = (zeit * std::f64::consts::TAU / 0.8) as f32;
    let punkte: Vec<Pos2> = (0..=24)
        .map(|i| {
            let a = start + i as f32 / 24.0 * std::f32::consts::TAU * 0.75;
            mitte + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    ui.painter()
        .add(Shape::line(punkte, Stroke::new(2.0, farbe)));
    ui.ctx().request_repaint();
}

/// Platzhalterbalken mit wanderndem Schimmer.
pub fn schimmer(ui: &mut Ui, f: &Farben, anteil: f32, zeit: f64) {
    let breite = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(breite, 18.0), Sense::hover());
    let balken = Rect::from_min_size(rect.min, vec2(breite * anteil, 18.0));
    ui.painter()
        .rect_filled(balken, CornerRadius::same(6), f.bg_hover);
    let phase = ((zeit / 1.4).fract() as f32) * 2.8 - 1.2;
    let x = balken.left() + phase * breite;
    let glanz =
        Rect::from_min_size(pos2(x, balken.top()), vec2(breite * 0.5, 18.0)).intersect(balken);
    if glanz.width() > 0.0 {
        let mut m = Mesh::default();
        let mitte = glanz.center().x;
        for (px, farbe) in [
            (glanz.left(), Color32::TRANSPARENT),
            (mitte, f.akzent_sanft),
            (glanz.right(), Color32::TRANSPARENT),
        ] {
            m.colored_vertex(pos2(px, glanz.top()), farbe);
            m.colored_vertex(pos2(px, glanz.bottom()), farbe);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(1, 2, 3);
        m.add_triangle(2, 3, 4);
        m.add_triangle(3, 4, 5);
        ui.painter().with_clip_rect(balken).add(Shape::mesh(m));
    }
    ui.ctx().request_repaint();
}

// MARK: Aufnahmeknopf, Welle, Orb

/// Kreis mit radialem Verlauf (Akzentkugel). `licht` ist der hellste Punkt
/// relativ zur Kreismitte (−1…1).
pub fn kugel(ui: &Ui, mitte: Pos2, radius: f32, farben: [Color32; 3], licht: Vec2, aussen: f32) {
    let mut m = Mesh::default();
    let quelle = mitte + licht * radius;
    let ringe = 14;
    let segmente = 96;
    let farbe_bei = |p: Pos2| {
        let t = ((p - quelle).length() / aussen).clamp(0.0, 1.0);
        if t < 0.5 {
            mischen(farben[0], farben[1], t * 2.0)
        } else {
            mischen(farben[1], farben[2], (t - 0.5) * 2.0)
        }
    };
    m.colored_vertex(quelle, farbe_bei(quelle));
    for ring in 1..=ringe {
        let s = ring as f32 / ringe as f32;
        for k in 0..segmente {
            let a = k as f32 / segmente as f32 * std::f32::consts::TAU;
            let rand = mitte + vec2(a.cos(), a.sin()) * radius;
            let p = quelle + (rand - quelle) * s;
            m.colored_vertex(p, farbe_bei(p));
        }
    }
    // Auslaufring: ein physischer Pixel nach außen ins Transparente — ohne ihn
    // ist der Rand eines Meshes treppig (egui glättet nur Linien und Formen).
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    for k in 0..segmente {
        let a = k as f32 / segmente as f32 * std::f32::consts::TAU;
        let p = mitte + vec2(a.cos(), a.sin()) * (radius + pixel);
        m.colored_vertex(p, Color32::TRANSPARENT);
    }
    let seg = segmente as u32;
    for k in 0..seg {
        m.add_triangle(0, 1 + k, 1 + (k + 1) % seg);
    }
    for ring in 1..=ringe as u32 {
        let a0 = 1 + (ring - 1) * seg;
        let b0 = 1 + ring * seg;
        for k in 0..seg {
            let k1 = (k + 1) % seg;
            m.add_triangle(a0 + k, b0 + k, b0 + k1);
            m.add_triangle(a0 + k, b0 + k1, a0 + k1);
        }
    }
    ui.painter().add(Shape::mesh(m));
}

/// Weicher Schein unter einem Kreis (Schatten der Akzentkugel): ein radialer
/// Verlauf als ein Mesh, Deckkraft fällt weich (Gauß-ähnlich) nach außen ab —
/// keine gestapelten Kreise, die Ringe und Körnung zeigen.
pub fn schein(ui: &Ui, mitte: Pos2, radius: f32, farbe: Color32, weite: f32) {
    let mut m = Mesh::default();
    let ringe = 24;
    let segmente = 96u32;
    m.colored_vertex(mitte, mit_alpha(farbe, 0.55));
    for ring in 1..=ringe {
        let t = ring as f32 / ringe as f32;
        let r = (radius + weite) * t;
        // innen voll, ab dem Kreisrand weich auslaufen
        let aussen = ((r - radius) / weite).clamp(0.0, 1.0);
        let deckung = 0.55 * (-(aussen * aussen) * 4.0).exp() * (1.0 - aussen);
        for k in 0..segmente {
            let w = k as f32 / segmente as f32 * std::f32::consts::TAU;
            m.colored_vertex(
                mitte + vec2(w.cos(), w.sin()) * r,
                mit_alpha(farbe, deckung),
            );
        }
    }
    for k in 0..segmente {
        m.add_triangle(0, 1 + k, 1 + (k + 1) % segmente);
    }
    for ring in 1..ringe as u32 {
        let a0 = 1 + (ring - 1) * segmente;
        let b0 = 1 + ring * segmente;
        for k in 0..segmente {
            let k1 = (k + 1) % segmente;
            m.add_triangle(a0 + k, b0 + k, b0 + k1);
            m.add_triangle(a0 + k, b0 + k1, a0 + k1);
        }
    }
    ui.painter().add(Shape::mesh(m));
}

/// Der große Aufnahmeknopf mit Ringen, die dem Pegel folgen.
pub fn aufnahmeknopf(
    ui: &mut Ui,
    f: &Farben,
    aufnahme: bool,
    aktiv: bool,
    pegel: f32,
    zeit: f64,
) -> Response {
    let d = thema::SIZE_AUFNAHMEKNOPF;
    let (rect, r) = ui.allocate_exact_size(
        vec2(d, d),
        if aktiv {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let c = rect.center();
    let rad = d / 2.0;
    let alpha = if aktiv { 1.0 } else { 0.45 };
    if aufnahme {
        let ring = |s: f32, a: f32| {
            ui.painter().circle_stroke(
                c,
                rad * s - 0.75,
                Stroke::new(1.5, mit_alpha(f.akzent_normal, a.clamp(0.0, 1.0))),
            );
        };
        ring(1.10 + pegel * 0.45, 0.18 + pegel * 0.7);
        ring(1.3 + pegel * 0.7, pegel * 0.4);
        let puls = ((zeit / 1.6).fract()) as f32;
        let aus = 1.0 - (1.0 - puls).powi(2);
        ring(1.0 + aus * 0.9, 0.5 * (1.0 - aus));
        ui.ctx().request_repaint();
    }
    schein(
        ui,
        c + vec2(0.0, 12.0),
        rad * 0.85,
        mit_alpha(f.akzent_schein, alpha),
        30.0,
    );
    let farben = if aktiv {
        [f.akzent_hell, f.akzent_normal, f.akzent_tief]
    } else {
        [f.text_faint, f.text_faint, f.text_muted]
    };
    kugel(
        ui,
        c,
        rad,
        farben.map(|x| mit_alpha(x, alpha.max(0.6))),
        vec2(-0.3, -0.4),
        rad * 1.7,
    );
    // Glanzkante oben, Schattenkante unten.
    ui.painter().circle_stroke(
        c,
        rad - 0.5,
        Stroke::new(1.0, Color32::from_white_alpha(40)),
    );
    if aufnahme {
        let q = Rect::from_center_size(c, vec2(14.0, 14.0));
        ui.painter()
            .rect_filled(q, CornerRadius::same(3), Color32::WHITE);
    } else {
        Icon::Mikrofon.malen(
            ui,
            Rect::from_center_size(c, vec2(30.0, 30.0)),
            Color32::WHITE,
        );
    }
    let name = if aufnahme {
        "Aufnahme beenden (Leertaste)"
    } else {
        "Aufnahme starten (Leertaste)"
    };
    klickbar(r, aktiv, name).on_hover_text(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wellenart {
    Ruhe,
    Aufnahme,
    Gedaempft,
}

/// Die Pegelwelle: Kapseln, unten leicht gestaucht, oben zurückhaltend.
pub fn welle(ui: &mut Ui, f: &Farben, pegel: &[f32], art: Wellenart) {
    let hoehe = 54.0;
    let breite = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(breite, hoehe), Sense::hover());
    let n = pegel.len().max(1) as f32;
    let luecke = 3.0;
    let b = ((breite - luecke * (n - 1.0)) / n).max(2.0);
    for (i, &w) in pegel.iter().enumerate() {
        let h = if w <= 0.02 {
            4.0
        } else {
            (w.min(1.0).powf(1.15) * hoehe).clamp(4.0, hoehe)
        };
        let x = rect.left() + i as f32 * (b + luecke);
        let r = Rect::from_center_size(pos2(x + b / 2.0, rect.center().y), vec2(b, h));
        let farbe = match art {
            Wellenart::Aufnahme if w > 0.04 => None,
            Wellenart::Gedaempft => Some(mit_alpha(f.text_faint, 0.5)),
            _ => Some(f.balken_ruhe),
        };
        match farbe {
            Some(c) => {
                ui.painter().rect_filled(r, CornerRadius::same(255), c);
            }
            None => {
                // Geglättete Kapsel als Grund, darüber der senkrechte Verlauf
                // (oben hell, unten Akzent), um einen halben Pixel eingezogen.
                ui.painter()
                    .rect_filled(r, CornerRadius::same(255), f.akzent_normal);
                let r = r.shrink2(vec2(0.5, b / 2.0));
                let mut m = Mesh::default();
                m.colored_vertex(r.left_top(), f.akzent_hell);
                m.colored_vertex(r.right_top(), f.akzent_hell);
                m.colored_vertex(r.left_bottom(), f.akzent_normal);
                m.colored_vertex(r.right_bottom(), f.akzent_normal);
                m.add_triangle(0, 1, 2);
                m.add_triangle(1, 2, 3);
                ui.painter().add(Shape::mesh(m));
                let rad = b / 2.0;
                ui.painter()
                    .circle_filled(pos2(r.center().x, r.top()), rad, f.akzent_hell);
            }
        }
    }
}

/// Kleine Welle in den Verlaufszeilen.
pub fn funke(ui: &mut Ui, f: &Farben, werte: &[f32]) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(12.0 * 3.0, 10.0), Sense::hover());
    for (i, &w) in werte.iter().take(12).enumerate() {
        let h = 2.0 + w.clamp(0.0, 1.0) * 8.0;
        let x = rect.left() + i as f32 * 3.0 + 1.0;
        ui.painter().rect_filled(
            Rect::from_center_size(pos2(x, rect.center().y), vec2(2.0, h)),
            CornerRadius::same(1),
            mit_alpha(f.text_faint, 0.6),
        );
    }
    r
}

/// Kugel der Einführung mit Ringen und kleiner Welle.
pub fn orb(ui: &mut Ui, f: &Farben) {
    let (rect, _) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::hover());
    let c = rect.center();
    ui.painter()
        .circle_stroke(c, 57.5, Stroke::new(1.0, f.border_strong));
    ui.painter()
        .circle_stroke(c, 43.5, Stroke::new(1.0, f.border_subtle));
    kugel(
        ui,
        c,
        30.0,
        [f.akzent_hell, f.akzent_normal, f.akzent_tief],
        vec2(-0.16, -0.28),
        38.0,
    );
    let balken = [
        (2.2, 2.0),
        (2.4, 12.0),
        (2.4, 22.0),
        (2.4, 16.0),
        (2.4, 8.0),
        (2.0, 2.0),
    ];
    let gesamt: f32 = balken.iter().map(|b| b.0).sum::<f32>() + 3.0 * 5.0;
    let mut x = c.x - gesamt / 2.0;
    for (b, h) in balken {
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(x, c.y - h / 2.0), vec2(b, h)),
            CornerRadius::same(2),
            Color32::WHITE,
        );
        x += b + 3.0;
    }
}

/// Das App-Icon als Marke.
pub fn marke(ui: &mut Ui, groesse: f32) -> Response {
    // Mipmaps: das 160-px-Icon wird stark verkleinert; ohne sie flimmert es.
    let glatt = egui::TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    };
    ui.add(
        egui::Image::new(egui::include_image!("../icons/appicon.png"))
            .texture_options(glatt)
            .fit_to_exact_size(vec2(groesse, groesse)),
    )
}

// MARK: Popover

/// Ein Popover unter (oder neben) `anker`. Schließt bei Klick daneben oder Esc;
/// gibt `false` zurück, wenn es geschlossen werden soll.
pub fn popover(
    ctx: &egui::Context,
    f: &Farben,
    id: &str,
    anker: Rect,
    seitlich: bool,
    breite: f32,
    inhalt: impl FnOnce(&mut Ui),
) -> bool {
    // Ein Klick in ein aufgeklapptes Menü (Aufklappliste im Popover) ist
    // kein Klick daneben — erst danach schließen.
    let menue_offen = egui::Popup::is_any_open(ctx);
    let (pos, ausrichtung) = if seitlich {
        (
            pos2(anker.right() + 8.0, anker.bottom()),
            Align2::LEFT_BOTTOM,
        )
    } else {
        (pos2(anker.right(), anker.bottom() + 6.0), Align2::RIGHT_TOP)
    };
    let antwort = egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .pivot(ausrichtung)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(f.bg_raised)
                .stroke(Stroke::new(thema::SIZE_RAND, f.border_strong))
                .corner_radius(CornerRadius::same(thema::RADIUS_KARTE as u8))
                .shadow(egui::Shadow {
                    offset: [0, 10],
                    blur: 30,
                    spread: 0,
                    color: Color32::from_black_alpha(40),
                })
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(breite.min(ctx.content_rect().width() - thema::SPACE_4) - 20.0);
                    inhalt(ui);
                });
        });
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let daneben = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !antwort.response.rect.contains(p) && !anker.contains(p));
    menue_offen || !(esc || daneben)
}

/// Zeile in einer Popover-Liste mit Haken links und optional Zusatz rechts.
pub fn menuezeile(
    ui: &mut Ui,
    f: &Farben,
    titel: &str,
    zusatz: Option<&str>,
    gewaehlt: bool,
    aktiv: bool,
) -> Response {
    let breite = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(
        vec2(
            breite,
            if ui.ctx().content_rect().width() < thema::SIZE_KOMPAKT {
                thema::SIZE_TOUCH
            } else {
                28.0
            },
        ),
        if aktiv {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if r.hovered() && aktiv {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), f.bg_hover);
    }
    if gewaehlt {
        Icon::Haken.malen(
            ui,
            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(12.0, 12.0)),
            f.akzent_normal,
        );
    }
    let alpha = if aktiv { 1.0 } else { 0.4 };
    let mut job = LayoutJob::single_section(
        titel.to_string(),
        TextFormat {
            font_id: schrift(thema::FONT_SIZE_MD),
            color: mit_alpha(f.text_default, alpha),
            ..Default::default()
        },
    );
    job.wrap.max_rows = 1;
    job.wrap.max_width = (breite
        - if zusatz.is_some() {
            80.0
        } else {
            thema::SIZE_TOUCH
        })
    .max(thema::SPACE_4);
    job.wrap.break_anywhere = true;
    let g = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0),
        g,
        f.text_default,
    );
    if let Some(z) = zusatz {
        let g = text_mass(ui, z, schrift(11.0), f.text_faint);
        ui.painter().galley(
            pos2(
                rect.right() - 8.0 - g.size().x,
                rect.center().y - g.size().y / 2.0,
            ),
            g,
            f.text_faint,
        );
    }
    klickbar(r, aktiv, titel)
}

/// Waagerechte Trennlinie.
pub fn linie(ui: &mut Ui, f: &Farben, abstand: f32) {
    ui.add_space(abstand);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, f.border_subtle);
    ui.add_space(abstand);
}
