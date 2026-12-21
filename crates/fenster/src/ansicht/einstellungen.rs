//! Einstellungen als Blatt über dem Fenster: vier Reiter, gruppierte
//! Formulare wie in den Systemeinstellungen.

use tonfeder_domain::einstellungen::Einfuegen;
use tonfeder_domain::katalog::{self, Motor, SPRACHEN};
use tonfeder_domain::ptt::PortalStand;
use tonfeder_oberflaeche::bausteine::{
    self, abzeichen, fortschritt, knopf, schalter, textknopf, Knopfart,
};
use tonfeder_oberflaeche::egui::{
    self, pos2, vec2, Align, CornerRadius, Layout, Margin, Rect, Sense, Stroke, Ui,
};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben, Thema};

use crate::aktion::Aktion;
use crate::ansicht::{kopf, wahl};
use crate::modell::{
    FreigabeStand, McpStatus, Modell, Offen, Plattform, Reiter, UpdateLage, UpdateSchritt,
};

pub fn zeichnen(ctx: &egui::Context, m: &Modell, f: &Farben, reiter: Reiter, a: &mut Vec<Aktion>) {
    let modal = egui::Modal::new(egui::Id::unique("einstellungen"))
        .backdrop_color(egui::Color32::from_black_alpha(70))
        .frame(
            egui::Frame::new()
                .fill(f.bg_panel)
                .stroke(Stroke::new(thema::SIZE_RAND, f.border_strong))
                .corner_radius(CornerRadius::same(thema::RADIUS_PAPIER as u8))
                .inner_margin(Margin::ZERO),
        )
        .show(ctx, |ui| {
            ui.set_width(thema::SIZE_FORMULAR.min(ctx.content_rect().width() - thema::SPACE_4));
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            leiste(ui, m, f, reiter, a);
            let hoehe = (ctx.content_rect().height() - thema::SIZE_NAVIGATION * 2.)
                .clamp(thema::SIZE_AUFNAHMEKNOPF, thema::SIZE_FORMULAR);
            egui::ScrollArea::vertical()
                .max_height(hoehe)
                .min_scrolled_height(hoehe)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 16,
                            bottom: 20,
                        })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                            match reiter {
                                Reiter::Allgemein => allgemein(ui, m, f, a),
                                Reiter::PushToTalk => push_to_talk(ui, m, f, a),
                                Reiter::Modelle => modelle(ui, m, f, a),
                                Reiter::Daten => daten(ui, m, f, a),
                            }
                        });
                });
        });
    if modal.should_close() && !a.contains(&Aktion::Schliessen) {
        a.push(Aktion::Schliessen);
    }
}

fn leiste(ui: &mut Ui, m: &Modell, f: &Farben, aktiv: Reiter, a: &mut Vec<Aktion>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius {
            nw: 14,
            ne: 14,
            sw: 0,
            se: 0,
        },
        f.bg_canvas,
    );
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );
    ui.painter().text(
        pos2(rect.center().x, rect.top() + 14.0),
        egui::Align2::CENTER_CENTER,
        "Einstellungen",
        schrift_halbfett(13.0),
        f.text_default,
    );
    let breite = 92.0_f32.min(rect.width() / Reiter::ALLE.len() as f32);
    let start = rect.center().x - breite * 2.0;
    for (i, r) in Reiter::ALLE.into_iter().enumerate() {
        let feld = Rect::from_min_size(
            pos2(start + i as f32 * breite, rect.top() + 26.0),
            vec2(breite - 4.0, 44.0),
        );
        let resp = ui.interact(feld, ui.scope_id().with(("reiter", i)), Sense::click());
        let an = r == aktiv;
        if an || resp.hovered() {
            ui.painter().rect_filled(
                feld,
                CornerRadius::same(8),
                if an {
                    f.bg_raised
                } else {
                    bausteine::mit_alpha(f.bg_raised, 0.5)
                },
            );
        }
        let farbe = if an { f.akzent_normal } else { f.text_muted };
        let icon = match r {
            Reiter::Allgemein => Icon::Einstellungen,
            Reiter::PushToTalk => Icon::Tastatur,
            Reiter::Modelle => Icon::Welle,
            Reiter::Daten => Icon::Ordner,
        };
        icon.malen(
            ui,
            Rect::from_center_size(pos2(feld.center().x, feld.top() + 14.0), vec2(17.0, 17.0)),
            farbe,
        );
        ui.painter().text(
            pos2(feld.center().x, feld.top() + 33.0),
            egui::Align2::CENTER_CENTER,
            r.titel(),
            schrift_mittel(11.0),
            if an { f.text_default } else { f.text_muted },
        );
        if bausteine::klickbar(resp, true, r.titel()).clicked() {
            a.push(Aktion::Oeffnen(Offen::Einstellungen(r)));
        }
    }
    // Schließen rechts oben.
    let zu = Rect::from_center_size(
        pos2(rect.right() - 20.0, rect.top() + 16.0),
        vec2(22.0, 22.0),
    );
    let mut k = ui.new_child(egui::UiBuilder::new().max_rect(zu));
    if bausteine::iconknopf(&mut k, f, Icon::Schliessen, 12.0, "Schließen", false).clicked() {
        a.push(Aktion::Schliessen);
    }
    let _ = m;
}

/// Eine Gruppe: optionaler Titel, Karte mit Zeilen, optionale Fußnote.
fn gruppe(
    ui: &mut Ui,
    f: &Farben,
    titel: Option<&str>,
    fuss: Option<&str>,
    zeilen: impl FnOnce(&mut Ui),
) {
    if let Some(t) = titel {
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(t)
                    .font(schrift_halbfett(12.0))
                    .color(f.text_muted),
            );
        });
        ui.add_space(6.0);
    }
    egui::Frame::new()
        .fill(f.bg_raised)
        .stroke(Stroke::new(thema::SIZE_RAND, f.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: 12,
            right: 12,
            top: 2,
            bottom: 2,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            zeilen(ui);
        });
    if let Some(t) = fuss {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(t)
                        .font(schrift(11.5))
                        .color(f.text_faint),
                )
                .wrap(),
            );
        });
    }
    ui.add_space(18.0);
}

/// Zeile: Titel links, Bedienelement rechts. `trenner` zieht oben eine Linie.
fn zeile(ui: &mut Ui, f: &Farben, trenner: bool, titel: &str, rechts: impl FnOnce(&mut Ui)) {
    if trenner {
        let r = ui.cursor();
        ui.painter().hline(
            r.left()..=(r.left() + ui.available_width()),
            r.top(),
            Stroke::new(1.0, f.border_subtle),
        );
    }
    if ui.ctx().content_rect().width() < thema::SIZE_FORMULAR {
        ui.add_space(thema::SPACE_2);
        ui.label(
            egui::RichText::new(titel)
                .font(schrift_mittel(thema::FONT_SIZE_MD))
                .color(f.text_default),
        );
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(thema::SIZE_TOUCH);
            ui.spacing_mut().item_spacing = egui::Vec2::splat(thema::SPACE_2);
            rechts(ui);
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        ui.label(
            egui::RichText::new(titel)
                .font(schrift(thema::FONT_SIZE_MD))
                .color(f.text_default),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            rechts(ui);
        });
    });
}

/// Wie [`zeile`], aber der Titel trägt einen Hinweis beim Überfahren.
fn zeile_mit_hinweis(
    ui: &mut Ui,
    f: &Farben,
    trenner: bool,
    titel: &str,
    hinweis: &str,
    rechts: impl FnOnce(&mut Ui),
) {
    if trenner {
        let r = ui.cursor();
        ui.painter().hline(
            r.left()..=(r.left() + ui.available_width()),
            r.top(),
            Stroke::new(1.0, f.border_subtle),
        );
    }
    if ui.ctx().content_rect().width() < thema::SIZE_FORMULAR {
        ui.add_space(thema::SPACE_2);
        ui.label(
            egui::RichText::new(titel)
                .font(schrift_mittel(thema::FONT_SIZE_MD))
                .color(f.text_default),
        );
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(thema::SIZE_TOUCH);
            ui.spacing_mut().item_spacing = egui::Vec2::splat(thema::SPACE_2);
            rechts(ui);
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        ui.label(
            egui::RichText::new(titel)
                .font(schrift(thema::FONT_SIZE_MD))
                .color(f.text_default),
        )
        .on_hover_text(hinweis);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            rechts(ui);
        });
    });
}

fn allgemein(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    aktualisierung(ui, m, f, a);
    let k = m.modell();
    let fuss = format!("{} erkennt die Sprache selbst. Die Auswahl ist eine Anzeigehilfe. Die Fehlerrate findest du im Sprachmenü.", k.titel);
    gruppe(ui, f, None, Some(&fuss), |ui| {
        zeile(ui, f, false, "Mikrofon", |ui| {
            let mut namen: Vec<&str> = vec!["Systemvorgabe"];
            namen.extend(m.geraete.iter().map(String::as_str));
            let aktuell = m
                .einstellungen
                .mikrofon
                .as_deref()
                .filter(|n| m.geraete.iter().any(|g| g == n))
                .unwrap_or("Systemvorgabe");
            if let Some(i) = wahl::aufklapp(ui, f, "Mikrofon", aktuell, &namen, !m.beschaeftigt()) {
                a.push(Aktion::Mikrofon(if i == 0 {
                    None
                } else {
                    Some(namen[i].to_string())
                }));
            }
        });
        zeile(ui, f, true, "Deine Sprache", |ui| {
            let namen: Vec<&str> = SPRACHEN.iter().map(|s| s.name).collect();
            if let Some(i) = wahl::aufklapp(ui, f, "Deine Sprache", m.sprache().name, &namen, true)
            {
                a.push(Aktion::Sprache(SPRACHEN[i].id.into()));
            }
        });
    });
    gruppe(ui, f, Some("Darstellung"), None, |ui| {
        zeile(ui, f, false, "Erscheinungsbild", |ui| {
            let namen = ["System", "Hell", "Dunkel", "Mono"];
            let werte = ["system", "light", "dark", "mono"];
            let aktuell = werte
                .iter()
                .position(|w| *w == m.einstellungen.thema)
                .unwrap_or(0);
            if let Some(i) = wahl::aufklapp(ui, f, "Erscheinungsbild", namen[aktuell], &namen, true)
            {
                a.push(Aktion::Thema(werte[i].into()));
            }
        });
    });
    let fuss = match m.plattform {
        Plattform::Mac => "Tonfeder läuft weiter, wenn das Fenster zu ist — Push-to-Talk bleibt aktiv. Über das Symbol in der Menüleiste kommt das Fenster zurück.",
        Plattform::Windows => "Tonfeder läuft weiter, wenn das Fenster zu ist — Push-to-Talk bleibt aktiv. Über das Symbol im Infobereich kommt das Fenster zurück.",
        Plattform::Linux => "Die Anzeige erscheint, während du per Taste in eine andere App diktierst.",
    };
    gruppe(ui, f, None, Some(fuss), |ui| {
        zeile(ui, f, false, "Beim Anmelden starten", |ui| {
            let mut an = m.beim_anmelden;
            if schalter(ui, f, &mut an, true, "Beim Anmelden starten").changed() {
                a.push(Aktion::BeimAnmelden(an));
            }
        });
        zeile(ui, f, true, "Ton bei Start und Stopp", |ui| {
            let mut an = m.einstellungen.ton;
            if schalter(ui, f, &mut an, true, "Ton bei Start und Stopp").changed() {
                a.push(Aktion::Ton(an));
            }
        });
        zeile(ui, f, true, "Ton der Boxen herausfiltern", |ui| {
            let mut an = m.einstellungen.echo_filtern;
            if schalter(ui, f, &mut an, true, "Ton der Boxen herausfiltern")
                .on_hover_text(
                    "Entfernt aus dem Diktat, was aus den Lautsprechern kommt. Mit Kopfhörer unnötig.",
                )
                .changed()
            {
                a.push(Aktion::EchoFiltern(an));
            }
        });
        zeile_mit_hinweis(
            ui,
            f,
            true,
            "Lautsprecher",
            "Nur was über dieses Gerät läuft, wird aus dem Mikrofon herausgerechnet. Mit Kopfhörer: hier nicht wählen oder Filter ausschalten.",
            |ui| {
                let mut namen: Vec<&str> = vec!["Standardausgabe"];
                namen.extend(m.ausgaben.iter().map(String::as_str));
                let aktuell = m
                    .einstellungen
                    .echo_ausgabe
                    .as_deref()
                    .filter(|n| m.ausgaben.iter().any(|g| g == n))
                    .unwrap_or("Standardausgabe");
                let aktiv = m.einstellungen.echo_filtern && !m.beschaeftigt();
                if let Some(i) = wahl::aufklapp(ui, f, "Lautsprecher", aktuell, &namen, aktiv) {
                    a.push(Aktion::EchoAusgabe(if i == 0 {
                        None
                    } else {
                        Some(namen[i].to_string())
                    }));
                }
            },
        );
        zeile(
            ui,
            f,
            true,
            "Anzeige beim Diktieren in anderen Apps",
            |ui| {
                let mut an = m.einstellungen.anzeige_beim_diktieren;
                if schalter(ui, f, &mut an, true, "Anzeige beim Diktieren").changed() {
                    a.push(Aktion::AnzeigeBeimDiktieren(an));
                }
            },
        );
    });
    let _ = Thema::ALLE;
}

/// Version, Stand der Aktualisierung und die Automatik.
fn aktualisierung(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let fuss = match &m.update {
        UpdateLage::Verfuegbar {
            hinweis: Some(h), ..
        } => *h,
        UpdateLage::Fehler(t) => t.as_str(),
        _ => "Neue Fassungen kommen geprüft von GitHub. Automatisch eingespielt wird nur, wenn Tonfeder gerade nichts aufnimmt; Einstellungen, Verlauf und Modelle bleiben.",
    };
    gruppe(ui, f, Some("Aktualisierung"), Some(fuss), |ui| {
        zeile(ui, f, false, &format!("Tonfeder {}", m.version), |ui| {
            let frei = !m.beschaeftigt();
            match &m.update {
                UpdateLage::Unbekannt | UpdateLage::Aktuell | UpdateLage::Fehler(_) => {
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Jetzt prüfen", true).clicked() {
                        a.push(Aktion::UpdateSuchen);
                    }
                    if m.update == UpdateLage::Aktuell {
                        ui.label(
                            egui::RichText::new("Aktuell")
                                .font(schrift(12.5))
                                .color(f.text_faint),
                        );
                    }
                }
                UpdateLage::Sucht => {
                    ui.label(
                        egui::RichText::new("Sucht …")
                            .font(schrift(12.5))
                            .color(f.text_faint),
                    );
                }
                UpdateLage::Verfuegbar { fassung, hinweis } => {
                    if hinweis.is_none()
                        && knopf(
                            ui,
                            f,
                            Knopfart::Haupt,
                            None,
                            &format!("Auf {fassung} aktualisieren"),
                            frei,
                        )
                        .clicked()
                    {
                        a.push(Aktion::UpdateEinspielen);
                    }
                    if hinweis.is_some() {
                        abzeichen(
                            ui,
                            &format!("{fassung} verfügbar"),
                            f.akzent_normal,
                            f.akzent_sanft,
                        );
                    }
                }
                UpdateLage::Arbeit { schritt, anteil } => {
                    let text = match schritt {
                        UpdateSchritt::Laedt => format!("Lädt … {} %", (anteil * 100.0) as u32),
                        UpdateSchritt::Prueft => "Prüft …".to_string(),
                    };
                    ui.label(
                        egui::RichText::new(text)
                            .font(schrift(12.5))
                            .color(f.text_muted),
                    );
                    ui.add_space(10.0);
                    fortschritt(ui, f, *anteil, 120.0, 4.0);
                }
                UpdateLage::Neustart { fassung } => {
                    ui.label(
                        egui::RichText::new(format!("Startet {fassung} …"))
                            .font(schrift(12.5))
                            .color(f.text_muted),
                    );
                }
            }
        });
        zeile(ui, f, true, "Automatisch aktualisieren", |ui| {
            let mut an = m.einstellungen.auto_update;
            if schalter(ui, f, &mut an, true, "Automatisch aktualisieren").changed() {
                a.push(Aktion::UpdateAuto(an));
            }
        });
    });
}

fn push_to_talk(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let e = &m.einstellungen;
    let fuss = match m.plattform {
        Plattform::Mac => "Taste halten, sprechen, loslassen — der Text landet in der App, die gerade den Fokus hat. Esc verwirft. Kurze Tipper und Tastenkürzel (etwa ⌥L für @) lösen keine Aufnahme aus.",
        Plattform::Windows => "Taste halten, sprechen, loslassen — der Text landet in der App, die gerade den Fokus hat. Esc verwirft. Kurze Tipper und Tastenkürzel (etwa Strg+L) lösen keine Aufnahme aus.",
        Plattform::Linux => "Taste halten, sprechen, loslassen — der Text landet in der App, die gerade den Fokus hat. Esc verwirft. Kurze Tipper und Tastenkürzel (etwa Strg+L) lösen keine Aufnahme aus.",
    };
    gruppe(ui, f, None, Some(fuss), |ui| {
        zeile(ui, f, false, "Push-to-Talk", |ui| {
            let mut an = e.ptt_an;
            if schalter(ui, f, &mut an, true, "Push-to-Talk").changed() {
                a.push(Aktion::PttAn(an));
            }
        });
        // Portal-Fallback: nur wenn evdev nicht lesbar ist, vergibt der Desktop die Taste.
        if m.plattform == Plattform::Linux && e.ptt_an && !m.ptt_freigabe && e.linux_kurzbefehl {
            zeile(ui, f, true, "Taste", |ui| {
                let text = match &m.portal {
                    PortalStand::Bereit { taste: Some(t) } => t.clone(),
                    PortalStand::Bereit { taste: None } => "vom Desktop vergeben".into(),
                    PortalStand::Fragt | PortalStand::Aus => "wird angefragt …".into(),
                    PortalStand::OhneTaste => "keine festgelegt".into(),
                    PortalStand::Fehlt(_) => "nicht verfügbar".into(),
                };
                if knopf(ui, f, Knopfart::GeistKlein, None, "Erneut fragen", m.portal != PortalStand::Fragt)
                    .on_hover_text("Öffnet den Dialog deines Desktops erneut. Ändern geht auch in den Systemeinstellungen unter Tastenkürzel.")
                    .clicked()
                {
                    a.push(Aktion::PortalNeuFragen);
                }
                if knopf(ui, f, Knopfart::GeistKlein, None, "Nicht mehr nutzen", true)
                    .on_hover_text("Zurück zur Freigabe für Tastatur und Maus")
                    .clicked()
                {
                    a.push(Aktion::LinuxKurzbefehl(false));
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(text)
                        .font(schrift(12.0))
                        .color(f.text_muted),
                );
            });
        }
        if m.plattform.waehlt_taste() && (m.ptt_freigabe || m.plattform != Plattform::Linux) {
            zeile(ui, f, true, "Taste", |ui| {
                wahl::tastenwahl(ui, m, f, a, e.ptt_an)
            });
            if e.ptt_taste.tippt_mit_fuer(m.plattform.kennung()) {
                zeile(ui, f, true, "", |ui| {
                    ui.label(
                        egui::RichText::new("Hinweis: Diese Taste sieht auch die App im Vordergrund (z. B. Maustaste 4 = Zurück im Browser).")
                            .font(schrift(11.5))
                            .color(f.text_faint),
                    );
                });
            }
        }
    });
    if m.plattform == Plattform::Mac {
        gruppe(ui, f, Some("Berechtigung"), None, |ui| {
            zeile(ui, f, false, "Bedienungshilfen", |ui| {
                let (t, c) = if m.ptt_freigabe {
                    ("Erlaubt", f.ok_normal)
                } else {
                    ("Nicht erlaubt", f.warnung_normal)
                };
                ui.label(
                    egui::RichText::new(t)
                        .font(schrift(12.5))
                        .color(f.text_muted),
                );
                let (p, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                bausteine::punkt(ui, p.center(), 7.0, c, false);
            });
            if !m.ptt_freigabe {
                zeile(ui, f, true, "", |ui| {
                    if knopf(ui, f, Knopfart::GeistKlein, None, "Neu starten", true).clicked() {
                        a.push(Aktion::NeuStarten);
                    }
                    if knopf(
                        ui,
                        f,
                        Knopfart::GeistKlein,
                        None,
                        "Systemeinstellungen öffnen",
                        true,
                    )
                    .clicked()
                    {
                        a.push(Aktion::FreigabeAnfragen);
                    }
                });
            }
        });
    } else if m.plattform == Plattform::Linux && e.ptt_an {
        gruppe(ui, f, Some("Berechtigung"), None, |ui| {
            zeile(ui, f, false, "Tastatur & Maus", |ui| {
                let (t, c) = if m.ptt_freigabe {
                    ("Erlaubt", f.ok_normal)
                } else if m.linux_freigabe == FreigabeStand::Neuanmeldung {
                    ("Neuanmeldung nötig", f.warnung_normal)
                } else {
                    ("Nicht erlaubt", f.warnung_normal)
                };
                ui.label(
                    egui::RichText::new(t)
                        .font(schrift(12.5))
                        .color(f.text_muted),
                );
                let (p, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                bausteine::punkt(ui, p.center(), 7.0, c, false);
            });
            if !m.ptt_freigabe {
                kopf::freigabe_hinweis(ui, m, f, a);
            }
        });
    } else if e.ptt_an && !m.ptt_freigabe {
        kopf::freigabe_hinweis(ui, m, f, a);
        ui.add_space(18.0);
    }
    if !m.laufende_apps.is_empty() {
        let fuss = if e.ziel_app.is_some() {
            "Jedes Diktat geht in diese App — auch wenn gerade eine andere vorn ist. Sie wird dafür kurz nach vorn geholt."
        } else {
            "Der Text geht dorthin, wo beim Loslassen der Fokus ist. Eine feste App bekommt jedes Diktat, auch wenn sie im Hintergrund ist."
        };
        gruppe(ui, f, Some("Ziel"), Some(fuss), |ui| {
            zeile(ui, f, false, "Ziel-App", |ui| {
                wahl::zielwahl(ui, m, f, a, true)
            });
            zeile(ui, f, true, "Fokus danach zurückgeben", |ui| {
                let mut an = e.fokus_zurueck;
                if schalter(
                    ui,
                    f,
                    &mut an,
                    e.ziel_app.is_some(),
                    "Fokus danach zurückgeben",
                )
                .changed()
                {
                    a.push(Aktion::FokusZurueck(an));
                }
            });
        });
    }
    gruppe(
        ui,
        f,
        Some("Ausgabe"),
        Some("„Automatisch“ tippt in Terminals Zeichen für Zeichen und fügt überall sonst über die Zwischenablage ein — deren alter Inhalt kommt danach zurück. Enter ist praktisch, wenn der Text ein Befehl ist."),
        |ui| {
            zeile(ui, f, false, "Einfügen als", |ui| {
                if let Some(i) = wahl::aufklapp(ui, f, "Einfügen als", e.einfuegen.titel(), &Einfuegen::ALLE.map(|t| t.titel()), true) {
                    a.push(Aktion::EinfuegenArt(Einfuegen::ALLE[i]));
                }
            });
            zeile(ui, f, true, "Danach Enter drücken", |ui| {
                let mut an = e.enter_danach;
                if schalter(ui, f, &mut an, true, "Danach Enter drücken").changed() {
                    a.push(Aktion::EnterDanach(an));
                }
            });
            zeile(ui, f, true, "Test", |ui| {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Testtext senden", m.ptt_freigabe).clicked() {
                    a.push(Aktion::TestEinfuegen);
                }
            });
        },
    );
}

fn modelle(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let fuss = if m.motor == Motor::Phonon {
        "Phonon-2.5 rechnet auf der Neural Engine (CoreML). Quelle: huggingface.co/patimweb/phonon-2.5."
    } else {
        "Phonon-2.5 rechnet lokal auf der CPU (sherpa-onnx). Quelle: huggingface.co/patimweb/phonon-2.5."
    };
    gruppe(ui, f, None, Some(fuss), |ui| {
        for (i, k) in katalog::alle(m.motor).iter().enumerate() {
            if i > 0 {
                let r = ui.cursor();
                ui.painter().hline(
                    r.left()..=(r.left() + ui.available_width()),
                    r.top(),
                    Stroke::new(1.0, f.border_subtle),
                );
            }
            modellzeile(ui, m, f, k, a);
        }
    });
    if !m.alte_modelle.is_empty() {
        let fuss = format!(
            "{} Ordner im Modellordner stammen von Modellen, die es nicht mehr gibt. Entfernen gibt den Platz frei — dein aktuelles Modell bleibt unangetastet.",
            m.alte_modelle.len()
        );
        gruppe(ui, f, None, Some(&fuss), |ui| {
            zeile(ui, f, false, "Alte Modelle", |ui| {
                if knopf(
                    ui,
                    f,
                    Knopfart::GeistKlein,
                    None,
                    &format!("Alte Modelle entfernen ({})", m.alte_modelle_text),
                    true,
                )
                .clicked()
                {
                    a.push(Aktion::AlteModelleEntfernen);
                }
            });
        });
    }
    let fuss = format!(
        "Modelle liegen in {}. Fehlt das Modell im gewählten Ordner, lädt Tonfeder es dorthin neu.",
        m.modelle_ordner_text
    );
    gruppe(ui, f, None, Some(&fuss), |ui| {
        zeile(ui, f, false, "Ablage", |ui| {
            if knopf(
                ui,
                f,
                Knopfart::GeistKlein,
                None,
                "Im Dateimanager zeigen",
                true,
            )
            .clicked()
            {
                a.push(Aktion::ModellordnerZeigen);
            }
            if m.einstellungen.modelle_ordner.is_some()
                && knopf(ui, f, Knopfart::GeistKlein, None, "Standard", true).clicked()
            {
                a.push(Aktion::ModellordnerStandard);
            }
            if knopf(ui, f, Knopfart::GeistKlein, None, "Ordner wählen …", true).clicked() {
                a.push(Aktion::ModellordnerWaehlen);
            }
        });
    });
}

fn modellzeile(
    ui: &mut Ui,
    m: &Modell,
    f: &Farben,
    k: &'static katalog::Modell,
    a: &mut Vec<Aktion>,
) {
    let aktiv = m.modell().id == k.id && m.ist_installiert(k);
    let laedt = m.laedt == Some(k.id);
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                ui.label(
                    egui::RichText::new(k.titel)
                        .font(schrift_halbfett(13.0))
                        .color(f.text_default),
                );
                if aktiv {
                    abzeichen(ui, "Aktiv", f.ok_normal, f.ok_sanft);
                }
            });
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(format!("{} · {} MB", k.beschreibung, k.megabytes()))
                    .font(schrift(12.0))
                    .color(f.text_muted),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            if laedt {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Abbrechen", true).clicked() {
                    a.push(Aktion::DownloadAbbrechen);
                }
            } else if aktiv {
            } else if m.ist_installiert(k) {
                if bausteine::iconknopf(ui, f, Icon::Papierkorb, 13.0, "Löschen", true).clicked() {
                    a.push(Aktion::Oeffnen(Offen::ModellLoeschen(k.id)));
                }
                if knopf(
                    ui,
                    f,
                    Knopfart::GeistKlein,
                    None,
                    "Verwenden",
                    m.darf_wechseln(),
                )
                .clicked()
                {
                    a.push(Aktion::ModellWaehlen(k.id));
                }
            } else if knopf(
                ui,
                f,
                Knopfart::GeistKlein,
                Some(Icon::Laden),
                "Laden",
                m.darf_wechseln() && m.laedt.is_none(),
            )
            .clicked()
            {
                a.push(Aktion::ModellWaehlen(k.id));
                a.push(Aktion::ModellLaden);
            }
        });
    });
    if laedt {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let b = ui.available_width() - 60.0;
            fortschritt(ui, f, m.download_anteil(), b, 4.0);
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(format!("{} %", (m.download_anteil() * 100.0) as u32))
                    .font(schrift(11.0))
                    .color(f.text_faint),
            );
        });
    }
    ui.add_space(10.0);
}

/// Auswahl „… löschen nach“: Beschriftung und Tage (`None` = nie).
const TAGE_AUSWAHL: [(&str, Option<u32>); 5] = [
    ("Nie", None),
    ("1 Tag", Some(1)),
    ("2 Tage", Some(2)),
    ("7 Tage", Some(7)),
    ("30 Tage", Some(30)),
];

fn tage_index(wert: Option<u32>) -> usize {
    TAGE_AUSWAHL
        .iter()
        .position(|(_, t)| *t == wert)
        .unwrap_or(0)
}

fn tage_wert(i: usize) -> Option<u32> {
    TAGE_AUSWAHL.get(i).map(|(_, t)| *t).unwrap_or(None)
}

/// Der lokale MCP-Server: an/aus, Adresse, Token (für quiver und andere
/// Clients), Befehl für Claude Code.
fn mcp(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    gruppe(
        ui,
        f,
        Some("MCP-Server"),
        Some("KI-Assistenten wie Claude Code oder Claude Desktop lesen über diese Adresse deine Gespräche (nur lesen). Sie ist nur auf diesem Rechner erreichbar und nur mit Token."),
        |ui| {
            zeile(ui, f, false, "Für KI-Assistenten freigeben", |ui| {
                let mut an = m.einstellungen.mcp_an;
                if schalter(ui, f, &mut an, true, "MCP-Server").changed() {
                    a.push(Aktion::McpAn(an));
                }
            });
            let (text, farbe) = match &m.mcp {
                McpStatus::Aus => ("Aus".to_string(), f.text_faint),
                McpStatus::Laeuft { adresse } => (adresse.clone(), f.text_muted),
                McpStatus::Fehler(t) => (t.clone(), f.warnung_normal),
            };
            let laeuft = m.mcp.adresse().is_some();
            zeile(ui, f, true, "Adresse", |ui| {
                // Rechts nach links: der Knopf ganz rechts, die Adresse davor.
                if laeuft
                    && knopf(
                        ui,
                        f,
                        Knopfart::GeistKlein,
                        Some(Icon::Kopieren),
                        "Adresse kopieren",
                        true,
                    )
                    .clicked()
                {
                    a.push(Aktion::McpAdresseKopieren);
                }
                ui.label(egui::RichText::new(text).font(schrift(12.5)).color(farbe));
            });
            zeile(ui, f, true, "Token", |ui| {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Neues Token", m.einstellungen.mcp_an)
                    .clicked()
                {
                    a.push(Aktion::McpTokenNeu);
                }
                if knopf(
                    ui,
                    f,
                    Knopfart::GeistKlein,
                    Some(Icon::Kopieren),
                    "Token kopieren",
                    laeuft,
                )
                .clicked()
                {
                    a.push(Aktion::McpTokenKopieren);
                }
            });
            zeile(ui, f, true, "Claude Code", |ui| {
                if knopf(
                    ui,
                    f,
                    Knopfart::GeistKlein,
                    Some(Icon::Kopieren),
                    "Befehl kopieren",
                    laeuft,
                )
                .clicked()
                {
                    a.push(Aktion::McpBefehlKopieren);
                }
            });
        },
    );
}

fn daten(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let namen: Vec<&str> = TAGE_AUSWAHL.iter().map(|(n, _)| *n).collect();
    gruppe(
        ui,
        f,
        None,
        Some("Alte Aufnahmen werden nach der gewählten Zeit automatisch entfernt, zusätzlich bleiben höchstens die letzten 50. Alles liegt nur auf diesem Gerät."),
        |ui| {
            zeile(ui, f, false, "Aufnahmen als WAV behalten", |ui| {
                let mut an = m.einstellungen.aufnahmen_behalten;
                if schalter(ui, f, &mut an, true, "Aufnahmen behalten").changed() {
                    a.push(Aktion::AufnahmenBehalten(an));
                }
            });
            zeile(ui, f, true, "Aufnahmen löschen nach", |ui| {
                let aktuell = tage_index(m.einstellungen.aufnahmen_behalten_tage);
                if let Some(i) = wahl::aufklapp(
                    ui,
                    f,
                    "Aufnahmen löschen nach",
                    namen[aktuell],
                    &namen,
                    true,
                ) {
                    a.push(Aktion::AufnahmenBehaltenTage(tage_wert(i)));
                }
            });
            zeile(ui, f, true, "Aufnahmen", |ui| {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Löschen …", true).clicked() {
                    a.push(Aktion::AufnahmenLoeschen);
                }
                if knopf(ui, f, Knopfart::GeistKlein, None, "Zeigen", true).clicked() {
                    a.push(Aktion::AufnahmenZeigen);
                }
                ui.label(egui::RichText::new(&m.aufnahmen_groesse).font(schrift(12.5)).color(f.text_faint));
            });
        },
    );
    gruppe(
        ui,
        f,
        None,
        Some("Gespräche werden nach der gewählten Zeit automatisch entfernt. Gespeichert wird nur der Text, kein Audio."),
        |ui| {
            zeile(ui, f, false, "Gespräche löschen nach", |ui| {
                let aktuell = tage_index(m.einstellungen.gespraeche_behalten_tage);
                if let Some(i) = wahl::aufklapp(
                    ui,
                    f,
                    "Gespräche löschen nach",
                    namen[aktuell],
                    &namen,
                    true,
                ) {
                    a.push(Aktion::GespraecheBehaltenTage(tage_wert(i)));
                }
            });
            zeile(ui, f, true, "Gespräche", |ui| {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Zeigen", true).clicked() {
                    a.push(Aktion::GespraecheZeigen);
                }
                ui.label(
                    egui::RichText::new(format!("{} Gespräche", m.gespraeche.len()))
                        .font(schrift(12.5))
                        .color(f.text_faint),
                );
            });
        },
    );
    mcp(ui, m, f, a);
    gruppe(
        ui,
        f,
        None,
        Some("Das Protokoll enthält Zeiten und Fehlermeldungen, nie den diktierten Text."),
        |ui| {
            zeile(ui, f, false, "Verlauf löschen nach", |ui| {
                let aktuell = tage_index(m.einstellungen.verlauf_behalten_tage);
                if let Some(i) =
                    wahl::aufklapp(ui, f, "Verlauf löschen nach", namen[aktuell], &namen, true)
                {
                    a.push(Aktion::VerlaufBehaltenTage(tage_wert(i)));
                }
            });
            zeile(ui, f, true, "Verlauf", |ui| {
                if knopf(
                    ui,
                    f,
                    Knopfart::GeistKlein,
                    None,
                    "Leeren …",
                    !m.verlauf.eintraege.is_empty(),
                )
                .clicked()
                {
                    a.push(Aktion::Oeffnen(Offen::VerlaufLeeren));
                }
                ui.label(
                    egui::RichText::new(format!("{} Einträge", m.verlauf.eintraege.len()))
                        .font(schrift(12.5))
                        .color(f.text_faint),
                );
            });
            zeile(ui, f, true, "Protokoll", |ui| {
                if knopf(ui, f, Knopfart::GeistKlein, None, "Öffnen", true).clicked() {
                    a.push(Aktion::ProtokollOeffnen);
                }
            });
        },
    );
    let _ = textknopf;
}
