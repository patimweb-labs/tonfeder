//! Der Gesprächs-Bereich: Startansicht, laufendes Gespräch und beendetes
//! Gespräch. Reine Darstellung — jede Entscheidung kommt als [`Aktion`] zurück.

use tonfeder_domain::gespraech::{self, Gespraech, ICH};
use tonfeder_oberflaeche::bausteine::{self, knopf, schalter, Knopfart};
use tonfeder_oberflaeche::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Margin, Rect, Sense, Stroke, Ui,
};
use tonfeder_oberflaeche::icons::Icon;
use tonfeder_oberflaeche::thema::{self, schrift, schrift_halbfett, schrift_mittel, Farben};

use crate::aktion::Aktion;
use crate::modell::{GespraechLauf, GespraechZustand, Modell, Offen};

/// „mm:ss“ aus Millisekunden.
fn zeit(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub fn zeichnen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    match &m.gespraech {
        GespraechZustand::Start => {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let breite =
                        thema::SIZE_FORMULAR.min(ui.available_width() - thema::SPACE_4 * 2.);
                    let rand = (ui.available_width() - breite) / 2.;
                    ui.horizontal_top(|ui| {
                        ui.add_space(rand);
                        ui.vertical(|ui| {
                            ui.set_width(breite);
                            start(ui, m, f, a);
                            ui.add_space(thema::SPACE_4);
                        });
                    });
                });
        }
        GespraechZustand::Laeuft(lauf) => laeuft(ui, m, f, a, lauf),
        GespraechZustand::Angesehen(g) => angesehen(ui, m, f, a, g),
    }
}

fn start(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    ui.add_space(30.0);

    ui.vertical_centered(|ui| {
        ui.heading("Neue Mitschrift");
        ui.add_space(thema::SPACE_2);
        ui.label("Die Erkennung läuft lokal. Gespeichert wird nur der Text.");
    });
    ui.add_space(thema::SPACE_4);
    ausgang(ui, m, f, a);
    ui.label("Wähle den Ausgang der Gesprächs-App, etwa dein Headset. Für eine einzelne App spiele dort Ton ab und klicke auf „Aktualisieren“.");
    ui.add_space(thema::SPACE_4);
    // „Mein Mikrofon als Ich“.
    egui::Frame::new()
        .fill(f.bg_raised)
        .stroke(Stroke::new(thema::SIZE_RAND, f.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
                let mut an = m.gespraech_mikrofon_ich;
                if schalter(ui, f, &mut an, true, "Mein Mikrofon als Ich").changed() {
                    a.push(Aktion::GespraechMikrofonIch(an));
                }
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Mein Mikrofon als „Ich“")
                            .font(schrift(14.0))
                            .color(f.text_default),
                    );
                    let mikroname = m
                        .gespraech_mikrofon()
                        .map(str::to_string)
                        .unwrap_or_else(|| "Standard-Mikrofon".into());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&mikroname)
                                .font(schrift(thema::FONT_SIZE_SM))
                                .color(f.text_faint),
                        )
                        .truncate(),
                    )
                    .on_hover_text(mikroname);
                });
            });
        });

    ui.add_space(12.0);

    // Eingabegerät für den Mitschnitt (Vorgabe: das Diktat-Mikrofon).
    egui::Frame::new()
        .fill(f.bg_raised)
        .stroke(Stroke::new(thema::SIZE_RAND, f.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
                ui.label(
                    egui::RichText::new("Mikrofon")
                        .font(schrift(14.0))
                        .color(f.text_default),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut namen: Vec<&str> = vec!["Wie beim Diktat"];
                    namen.extend(m.geraete.iter().map(String::as_str));
                    let aktuell = match &m.einstellungen.gespraech_mikrofon {
                        Some(name) if m.geraete.iter().any(|g| g == name) => name.as_str(),
                        _ => "Wie beim Diktat",
                    };
                    if let Some(i) = crate::ansicht::wahl::aufklapp(
                        ui,
                        f,
                        "Mikrofon für Gespräch",
                        aktuell,
                        &namen,
                        m.gespraech_mikrofon_ich && !m.beschaeftigt(),
                    ) {
                        a.push(Aktion::GespraechMikrofon(if i == 0 {
                            None
                        } else {
                            Some(namen[i].to_string())
                        }));
                    }
                });
            });
        });

    ui.add_space(12.0);

    // Einwilligungs-Hinweis.
    egui::Frame::new()
        .fill(bausteine::mit_alpha(f.warnung_normal, 0.10))
        .stroke(Stroke::new(
            thema::SIZE_RAND,
            bausteine::mit_alpha(f.warnung_normal, 0.25),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                Icon::Hinweis.malen(
                    ui,
                    Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(14.0, 14.0)),
                    f.warnung_normal,
                );
                ui.add_space(20.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Bitte informiere alle Teilnehmenden, dass mitgeschrieben wird. Während das Gespräch läuft, zeigt Tonfeder das deutlich an.",
                        )
                        .font(schrift(12.5))
                        .color(f.text_muted),
                    )
                    .wrap(),
                );
            });
        });

    // Warum der Systemton fehlt (auf dem Mac: macOS < 14.2). `None` heißt,
    // er ist da — dann gibt es keinen Hinweis.
    if let Some(h) = &m.systemton_hinweis {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(format!(
                "{h} — das Gespräch läuft dann nur mit dem Mikrofon."
            ))
            .font(schrift(12.0))
            .color(f.text_faint),
        );
    }
    ui.add_space(thema::SPACE_4);
    ui.vertical_centered(|ui| {
        let name = if m.gespraech_mikrofon_ich && m.gespraech_quelle().is_some() {
            "Gespräch starten"
        } else {
            "Mitschrift starten"
        };
        if knopf(
            ui,
            f,
            Knopfart::HauptGross,
            Some(Icon::Personen),
            name,
            m.gespraech_startbar(),
        )
        .clicked()
        {
            a.push(Aktion::GespraechStarten);
        }
        if !m.bereit() {
            ui.label("Das Sprachmodell ist noch nicht bereit.");
        } else if !m.gespraech_mikrofon_ich && m.gespraech_quelle().is_none() {
            ui.label("Wähle mindestens eine Tonquelle.");
        }
    });
}

fn ausgang(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    bausteine::ueberschrift(ui, f, "RECHNERTON");
    ui.add_space(thema::SPACE_2);
    let quellen = m.quellen();
    let namen: Vec<_> = quellen.iter().map(|(n, _)| n.as_str()).collect();
    let aktuell = quellen
        .iter()
        .find(|(_, q)| q.as_ref() == m.gespraech_quelle())
        .map_or("Aus", |(n, _)| n.as_str());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(thema::SPACE_2, thema::SPACE_2);
        if let Some(i) = super::wahl::aufklapp(
            ui,
            f,
            "Rechnerton",
            aktuell,
            &namen,
            m.systemton_hinweis.is_none(),
        ) {
            a.push(Aktion::GespraechSystem(quellen[i].1.clone()));
        }
        if knopf(ui, f, Knopfart::GeistKlein, None, "Aktualisieren", true).clicked() {
            a.push(Aktion::ProgrammeAktualisieren);
        }
    });
    ui.add_space(thema::SPACE_2);
}

fn laeuft(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>, lauf: &GespraechLauf) {
    kopfband(ui, m, f, a, None, lauf.gespraech.dauer, &lauf.gespraech);
    if lauf.pausiert {
        ui.horizontal(|ui| {
            ui.add_space(thema::SPACE_4);
            ui.vertical(|ui| ausgang(ui, m, f, a));
        });
    }
    chat(
        ui,
        f,
        a,
        &lauf.gespraech,
        &lauf.offen,
        lauf.systemton_hinweis.as_deref(),
    );
}

fn angesehen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>, g: &Gespraech) {
    kopfband(ui, m, f, a, Some(g), g.dauer, g);
    chat(ui, f, a, g, &[], None);
}

/// Kopf eines Gesprächs in zwei Zeilen, damit nichts überläuft:
/// oben Titel (bzw. „LÄUFT“ + Dauer) links und die Aktionen rechts — der Titel
/// bekommt nur, was übrig bleibt, und wird gekürzt; darunter die Teilnehmer,
/// die bei Bedarf umbrechen. Ein Klick auf einen Teilnehmer öffnet die
/// Teilnehmer-Ansicht zum Benennen.
#[allow(clippy::too_many_arguments)]
fn kopfband(
    ui: &mut Ui,
    m: &Modell,
    f: &Farben,
    a: &mut Vec<Aktion>,
    gesehen: Option<&Gespraech>,
    dauer_ms: u64,
    g: &Gespraech,
) {
    let schmal = ui.available_width() < thema::SIZE_KOMPAKT;
    let rand = if schmal {
        thema::SPACE_3
    } else {
        thema::SPACE_7
    } as i8;
    let vertikal = if ui.available_height() < thema::SIZE_MINIMUM {
        thema::SPACE_1
    } else {
        thema::SPACE_3
    } as i8;
    let oben = ui.cursor().top();
    egui::Frame::new()
        .inner_margin(Margin {
            left: rand,
            right: rand,
            top: vertikal,
            bottom: vertikal,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if schmal && gesehen.is_none() {
                ui.horizontal(|ui| {
                    titel(ui, m, f, a, gesehen, dauer_ms);
                    if g.sprecher.iter().any(|s| !s.ist_ich) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if knopf(
                                ui,
                                f,
                                Knopfart::GeistKlein,
                                Some(Icon::Personen),
                                "Namen",
                                true,
                            )
                            .clicked()
                            {
                                a.push(Aktion::Oeffnen(Offen::Teilnehmer));
                            }
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = thema::SPACE_2;
                    aktionen(ui, m, f, a, false, true);
                });
            } else {
                ui.horizontal(|ui| {
                    ui.set_min_height(36.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                        aktionen(ui, m, f, a, gesehen.is_some(), schmal);
                        ui.add_space(8.0);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            titel(ui, m, f, a, gesehen, dauer_ms);
                        });
                    });
                });
            }
            if schmal && gesehen.is_none() {
                if let GespraechZustand::Laeuft(l) = &m.gespraech {
                    if !l.pausiert {
                        ui.add_space(thema::SPACE_2);
                        ui.columns(2, |spalten| {
                            if m.gespraech_mikrofon_ich {
                                spur_kompakt(&mut spalten[0], f, "Mikrofon", l.spuren[0]);
                            }
                            if l.systemton {
                                spur_kompakt(
                                    &mut spalten[usize::from(m.gespraech_mikrofon_ich)],
                                    f,
                                    if l.systemton_hoerbar {
                                        "Systemton hörbar"
                                    } else {
                                        "Systemton still"
                                    },
                                    l.spuren[1],
                                );
                            }
                        });
                    }
                }
                return;
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for s in &g.sprecher {
                    let name = if s.ist_ich {
                        "Ich".to_string()
                    } else {
                        g.sprecher_name(&s.id)
                    };
                    if teilnehmer_chip(ui, f, &name, f.person(s.farbe_index), !s.ist_ich).clicked()
                    {
                        a.push(Aktion::Oeffnen(Offen::Teilnehmer));
                    }
                }
                if let GespraechZustand::Laeuft(l) = &m.gespraech {
                    if !l.pausiert {
                        if m.gespraech_mikrofon_ich {
                            pegel(
                                ui,
                                f,
                                "Mikrofon",
                                m.gespraech_mikrofon().unwrap_or("Standard-Mikrofon"),
                                l.spuren[0],
                            );
                        }
                        if l.systemton {
                            pegel(
                                ui,
                                f,
                                if l.systemton_hoerbar {
                                    "Systemton hörbar"
                                } else {
                                    "Systemton still"
                                },
                                &g.quelle,
                                l.spuren[1],
                            );
                        }
                    }
                }
                if g.sprecher.iter().any(|s| !s.ist_ich)
                    && knopf(
                        ui,
                        f,
                        Knopfart::GeistKlein,
                        Some(Icon::Personen),
                        "Namen vergeben",
                        true,
                    )
                    .clicked()
                {
                    a.push(Aktion::Oeffnen(Offen::Teilnehmer));
                }
            });
        });
    let unten = ui.cursor().top();
    let breite = ui.max_rect().x_range();
    let _ = oben;
    ui.painter().hline(
        breite,
        unten - 0.5,
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
    );
}

/// Links im Kopf: „LÄUFT“ mit Dauer, sonst der (gekürzte) Titel oder das Feld
/// zum Bearbeiten.
fn titel(
    ui: &mut Ui,
    m: &Modell,
    f: &Farben,
    a: &mut Vec<Aktion>,
    gesehen: Option<&Gespraech>,
    dauer_ms: u64,
) {
    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
    match gesehen {
        None => {
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            bausteine::punkt(ui, r.center(), 8.0, f.warnung_normal, true);
            ui.label(bausteine::gesperrt(
                if matches!(&m.gespraech,GespraechZustand::Laeuft(l) if l.pausiert) {
                    "PAUSE"
                } else {
                    "LÄUFT"
                },
                schrift_halbfett(11.0),
                f.text_muted,
                0.9,
            ));
            ui.label(
                egui::RichText::new(zeit(dauer_ms))
                    .font(schrift(thema::FONT_SIZE_UHR))
                    .color(f.text_default),
            );
        }
        Some(g) if m.gespraech_titel_bearbeiten => {
            let mut titel = g.titel.clone();
            let r = ui.add(
                egui::TextEdit::singleline(&mut titel)
                    .font(schrift_halbfett(17.0))
                    .text_color(f.text_default)
                    .desired_width(ui.available_width().clamp(120.0, 420.0)),
            );
            if r.changed() {
                a.push(Aktion::GespraechTitel(titel));
            }
        }
        Some(g) => {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&g.titel)
                        .font(schrift_halbfett(17.0))
                        .color(f.text_default),
                )
                .truncate(),
            );
        }
    }
}

/// Rechts im Kopf (von rechts nach links gesetzt). Schmal nur Symbole, die
/// ihren Namen als Tooltip tragen.
fn aktionen(ui: &mut Ui, m: &Modell, f: &Farben, a: &mut Vec<Aktion>, gesehen: bool, schmal: bool) {
    if !gesehen {
        if knopf(ui, f, Knopfart::Geist, Some(Icon::Stopp), "Beenden", true).clicked() {
            a.push(Aktion::GespraechBeenden);
        }
        let name = if matches!(&m.gespraech,GespraechZustand::Laeuft(l) if l.pausiert) {
            "Fortsetzen"
        } else {
            "Pause"
        };
        if knopf(ui, f, Knopfart::Geist, None, name, true).clicked() {
            a.push(Aktion::GespraechPause);
        }
        return;
    }
    let mut taste = |ui: &mut Ui, icon: Icon, name: &str, aktion: Aktion| {
        let r = if schmal {
            bausteine::iconknopf(ui, f, icon, 15.0, name, false)
        } else {
            knopf(ui, f, Knopfart::GeistKlein, Some(icon), name, true)
        };
        if r.clicked() {
            a.push(aktion);
        }
    };
    taste(
        ui,
        Icon::Papierkorb,
        "Löschen",
        Aktion::Oeffnen(Offen::GespraechLoeschen),
    );
    let (icon, name) = if m.gespraech_titel_bearbeiten {
        (Icon::Haken, "Fertig")
    } else {
        (Icon::Bearbeiten, "Titel")
    };
    taste(
        ui,
        icon,
        name,
        Aktion::GespraechTitelBearbeiten(!m.gespraech_titel_bearbeiten),
    );
}

/// Die Teilnehmer-Ansicht: jede erkannte Stimme bekommt einen Namen; hat die
/// Stimmerkennung eine Person doppelt angelegt, lässt sie sich (im fertigen
/// Gespräch) mit einer anderen zusammenlegen.
pub fn teilnehmer(ctx: &egui::Context, m: &Modell, f: &Farben, a: &mut Vec<Aktion>) {
    let (g, fertig) = match &m.gespraech {
        GespraechZustand::Laeuft(l) => (&l.gespraech, false),
        GespraechZustand::Angesehen(g) => (g, true),
        GespraechZustand::Start => {
            a.push(Aktion::Schliessen);
            return;
        }
    };
    let andere: Vec<&tonfeder_domain::gespraech::Sprecher> =
        g.sprecher.iter().filter(|s| !s.ist_ich).collect();
    let modal = egui::Modal::new(egui::Id::unique("teilnehmer"))
        .backdrop_color(egui::Color32::from_black_alpha(60))
        .frame(
            egui::Frame::new()
                .fill(f.bg_raised)
                .stroke(Stroke::new(thema::SIZE_RAND, f.border_strong))
                .corner_radius(CornerRadius::same(thema::RADIUS_KARTE as u8))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            let breite = (ctx.content_rect().width()-thema::SPACE_7*2.).min(thema::SIZE_FORMULAR);
            ui.set_width(breite);
            ui.label(
                egui::RichText::new("Teilnehmer")
                    .font(schrift_halbfett(thema::FONT_SIZE_XL))
                    .color(f.text_default),
            );
            ui.add_space(4.0);
            let erklaerung = if fertig {
                "Gib den erkannten Stimmen Namen. Hat Tonfeder eine Person doppelt erkannt, leg sie zusammen."
            } else {
                "Gib den erkannten Stimmen Namen. Zusammenlegen geht, sobald das Gespräch beendet ist."
            };
            ui.label(
                egui::RichText::new(erklaerung)
                    .font(schrift(thema::FONT_SIZE_MD))
                    .color(f.text_muted),
            );
            ui.add_space(12.0);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 260.0).max(120.0))
                .show(ui, |ui| {
                    for s in &andere {
                        teilnehmer_zeile(ui, f, a, g, s, &andere, fertig);
                    }
                });
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if knopf(ui, f, Knopfart::Haupt, None, "Fertig", true).clicked() {
                    a.push(Aktion::Schliessen);
                }
            });
        });
    if modal.should_close() && !a.contains(&Aktion::Schliessen) {
        a.push(Aktion::Schliessen);
    }
}

fn teilnehmer_zeile(
    ui: &mut Ui,
    f: &Farben,
    a: &mut Vec<Aktion>,
    g: &Gespraech,
    s: &tonfeder_domain::gespraech::Sprecher,
    andere: &[&tonfeder_domain::gespraech::Sprecher],
    fertig: bool,
) {
    let stapeln = ui.available_width() < thema::SIZE_FORMULAR - thema::SPACE_7;
    let vorgabe = g.sprecher_name(&s.id);
    let zusammenlegen = |ui: &mut Ui, a: &mut Vec<Aktion>| {
        if fertig && andere.len() > 1 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ziele: Vec<&tonfeder_domain::gespraech::Sprecher> =
                    andere.iter().copied().filter(|z| z.id != s.id).collect();
                let namen: Vec<String> = ziele.iter().map(|z| g.sprecher_name(&z.id)).collect();
                let optionen: Vec<&str> = namen.iter().map(String::as_str).collect();
                if let Some(i) = super::wahl::aufklapp(
                    ui,
                    f,
                    &format!("{vorgabe} zusammenlegen mit"),
                    "Zusammenlegen mit …",
                    &optionen,
                    true,
                ) {
                    a.push(Aktion::SprecherZusammenlegen(
                        s.id.clone(),
                        ziele[i].id.clone(),
                    ));
                }
            });
        }
    };
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);

        avatar(ui, f, &vorgabe, f.person(s.farbe_index), false);
        let mut name = s.name.clone().unwrap_or_default();
        let feld = ui.add(
            egui::TextEdit::singleline(&mut name)
                .font(schrift(thema::FONT_SIZE_MD))
                .text_color(f.text_default)
                .hint_text(vorgabe.as_str())
                .align(Align2::LEFT_CENTER)
                .margin(Margin::symmetric(10, 7))
                .desired_width(if stapeln {
                    (ui.available_width() - thema::SIZE_AUFNAHMEKNOPF).max(thema::SIZE_TOUCH)
                } else {
                    180.0
                }),
        );
        if feld.changed() {
            a.push(Aktion::SprecherName(s.id.clone(), name));
        }
        let n = g.abschnitte_von(&s.id);
        ui.label(
            egui::RichText::new(if n == 1 {
                "1 Beitrag".to_string()
            } else {
                format!("{n} Beiträge")
            })
            .font(schrift(12.0))
            .color(f.text_faint),
        );
        if !stapeln {
            zusammenlegen(ui, a);
        }
    });
    if stapeln && fertig && andere.len() > 1 {
        ui.horizontal(|ui| zusammenlegen(ui, a));
    }
    ui.add_space(thema::SPACE_2);
}

/// Teilnehmer-Chip: farbiger Punkt + Name.
fn teilnehmer_chip(
    ui: &mut Ui,
    f: &Farben,
    name: &str,
    farbe: Color32,
    klickbar: bool,
) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(name.to_string(), schrift_mittel(12.5), f.text_default);
    let breite = 12.0 + 8.0 + 6.0 + g.size().x + 12.0;
    let sinn = if klickbar {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(breite, 30.0), sinn);
    let p = ui.painter();
    let flaeche = if klickbar && r.hovered() {
        f.border_subtle
    } else {
        f.bg_hover
    };
    p.rect_filled(rect, CornerRadius::same(255), flaeche);
    p.rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(thema::SIZE_RAND, f.border_subtle),
        egui::StrokeKind::Inside,
    );
    bausteine::punkt(
        ui,
        pos2(rect.left() + 16.0, rect.center().y),
        8.0,
        farbe,
        false,
    );
    p.galley(
        pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0),
        g,
        f.text_default,
    );
    if klickbar {
        bausteine::klickbar(r, true, &format!("{name} benennen"))
    } else {
        r
    }
}

fn spur_kompakt(ui: &mut Ui, f: &Farben, name: &str, wert: f32) {
    ui.label(
        egui::RichText::new(name)
            .font(schrift_mittel(thema::FONT_SIZE_SM))
            .color(f.text_muted),
    );
    ui.add_space(thema::SPACE_1);
    bausteine::fortschritt(ui, f, wert, ui.available_width(), thema::SPACE_1);
}

/// Jede aktive Quelle hat einen eigenen Pegel.
fn pegel(ui: &mut Ui, f: &Farben, name: &str, quelle: &str, wert: f32) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(name)
                .font(schrift_mittel(thema::FONT_SIZE_SM))
                .color(f.text_muted),
        )
        .on_hover_text(quelle);
        bausteine::fortschritt(ui, f, wert, thema::SIZE_KNOPF * 2., thema::SPACE_1)
            .on_hover_text(quelle);
    });
}

fn chat(
    ui: &mut Ui,
    f: &Farben,
    a: &mut Vec<Aktion>,
    g: &Gespraech,
    offen: &[crate::modell::OffenerAbschnitt],
    systemton_hinweis: Option<&str>,
) {
    // Innenabstand links/rechts wie im Rest der App, damit Blasen und Avatare
    // nicht an der Linie zur Seitenleiste (bzw. am Fensterrand) kleben.
    let rand = if ui.available_width() < thema::SIZE_KOMPAKT {
        thema::SPACE_3
    } else {
        thema::SPACE_7
    };
    let verfuegbar = ui.available_rect_before_wrap();
    let innen = Rect::from_min_max(
        pos2(verfuegbar.left() + rand, verfuegbar.top()),
        pos2(verfuegbar.right() - rand, verfuegbar.bottom()),
    );
    let mut kind = ui.new_child(egui::UiBuilder::new().max_rect(innen));
    let ui = &mut kind;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

    if let Some(h) = systemton_hinweis {
        ui.add_space(thema::SPACE_2);
        ui.horizontal_top(|ui| {
            let (r, _) =
                ui.allocate_exact_size(egui::Vec2::splat(thema::FONT_SIZE_MD), Sense::hover());
            Icon::Hinweis.malen(ui, r, f.warnung_normal);
            ui.add_space(thema::SPACE_2);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(h)
                        .font(schrift(thema::FONT_SIZE_SM))
                        .color(f.text_muted),
                )
                .wrap(),
            );
        });
        ui.add_space(thema::SPACE_2);
    }

    // Chatfläche (Blasen), automatisch unten — außer der Nutzer scrollt hoch.
    let fuss_hoehe = thema::SIZE_NAVIGATION;
    let flaeche_h = (ui.available_height() - fuss_hoehe).max(thema::SIZE_TOUCH);
    let (flaeche, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), flaeche_h), Sense::hover());
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(flaeche));
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(&mut cu, |ui| {
            ui.set_width(ui.available_width());
            for b in gespraech::blasen(&g.abschnitte) {
                let name = g.sprecher_name(&b.sprecher_id);
                let farbe_index = g
                    .sprecher
                    .iter()
                    .find(|x| x.id == b.sprecher_id)
                    .map(|x| x.farbe_index)
                    .unwrap_or(0);
                let ist_ich = b.sprecher_id == ICH;
                blase(
                    ui,
                    f,
                    &name,
                    farbe_index,
                    ist_ich,
                    b.start_ms,
                    Some(&b.text),
                );
            }
            for o in offen {
                let name = g.sprecher_name(&o.sprecher_id);
                let farbe_index = g
                    .sprecher
                    .iter()
                    .find(|x| x.id == o.sprecher_id)
                    .map(|x| x.farbe_index)
                    .unwrap_or(0);
                let ist_ich = o.sprecher_id == ICH;
                blase(ui, f, &name, farbe_index, ist_ich, o.start_ms, None);
            }
            ui.add_space(12.0);
        });

    // Fuß: Hinweis links, Knöpfe rechts — mit demselben Innenabstand.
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
            let aktiv = !g.abschnitte.is_empty();
            // Rechteste Aktion zuerst („Als Markdown …“), dann links davon „Kopieren“.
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
                a.push(Aktion::GespraechKopieren);
            }
        });
    });
}

/// Eine Sprechblase: links die Anderen, rechts „Ich“ in Akzentfarbe. `None`
/// als Text zeichnet „…“ (der Abschnitt wird gerade erkannt).
fn blase(
    ui: &mut Ui,
    f: &Farben,
    name: &str,
    farbe_index: u8,
    ist_ich: bool,
    start_ms: u64,
    text: Option<&str>,
) {
    let farbe = f.person(farbe_index);
    let inhalt = text.unwrap_or("…");
    // Höchstens ~75 % der Spalte, damit rechts („Ich“) bzw. links (Andere)
    // immer Luft zum Rand bleibt und lange Sätze sauber umbrechen.
    let breite = (ui.available_width() * 0.75).min(thema::SIZE_KOMPAKT);
    let text_breite = (breite - 28.0 - 12.0 - 28.0).max(120.0);

    // Breite der Blase aus dem gesetzten Text, damit „Ich“ rechtsbündig sitzen
    // kann, ohne dass ein Rechts-nach-links-Layout die ganze Höhe belegt
    // (egui: with_layout/right_to_left füllt die restliche Fläche).
    let schrift_text = schrift(15.0);
    let text_w = ui
        .fonts_mut(|fo| {
            fo.layout(
                inhalt.to_owned(),
                schrift_text.clone(),
                f.text_default,
                text_breite,
            )
        })
        .size()
        .x;
    let kopf = kopfzeile(f, name, farbe, start_ms, ist_ich);
    let kopf_w = ui.fonts_mut(|fo| fo.layout_job(kopf.clone())).size().x;
    let spalte = (text_w + 28.0).max(kopf_w);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if ist_ich {
            ui.add_space((ui.available_width() - spalte - 12.0 - 28.0).max(0.0));
        } else {
            avatar(ui, f, name, farbe, ist_ich);
            ui.add_space(12.0);
        }
        let ausrichtung = if ist_ich { Align::Max } else { Align::Min };
        ui.allocate_ui_with_layout(vec2(spalte, 0.0), Layout::top_down(ausrichtung), |ui| {
            ui.label(kopf);
            ui.add_space(3.0);
            let ecke = if ist_ich {
                CornerRadius {
                    nw: 14,
                    ne: 4,
                    sw: 14,
                    se: 14,
                }
            } else {
                CornerRadius {
                    nw: 4,
                    ne: 14,
                    sw: 14,
                    se: 14,
                }
            };
            egui::Frame::new()
                .fill(if ist_ich {
                    bausteine::mit_alpha(f.akzent_normal, 0.09)
                } else {
                    f.bg_raised
                })
                .stroke(Stroke::new(
                    if ist_ich { 1.2 } else { 1.0 },
                    if ist_ich {
                        bausteine::mit_alpha(f.akzent_normal, 0.30)
                    } else {
                        f.border_subtle
                    },
                ))
                .corner_radius(ecke)
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 10,
                    bottom: 10,
                })
                .show(ui, |ui| {
                    ui.set_max_width(text_breite);
                    // Text in der Blase immer linksbündig, auch bei „Ich“.
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(inhalt)
                                    .font(schrift_text.clone())
                                    .color(f.text_default),
                            )
                            .wrap(),
                        );
                    });
                });
        });
        if ist_ich {
            ui.add_space(12.0);
            avatar(ui, f, name, farbe, ist_ich);
        }
    });
    ui.add_space(12.0);
}

/// Avatar: „Ich“ schreibt sich aus, andere zeigen ihren Anfangsbuchstaben.
fn avatar(ui: &mut Ui, f: &Farben, name: &str, farbe: egui::Color32, ist_ich: bool) {
    let (ar, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
    ui.painter().circle_filled(ar.center(), 14.0, farbe);
    let (zeichen, groesse) = if ist_ich {
        ("Ich".to_owned(), 11.0)
    } else {
        let initial: String = name
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        (initial, 12.0)
    };
    ui.painter().text(
        ar.center(),
        Align2::CENTER_CENTER,
        zeichen,
        schrift_halbfett(groesse),
        f.text_on_accent,
    );
}

/// „Andere · 00:01“ bzw. „00:06 · Ich“ als eine Zeile.
fn kopfzeile(
    f: &Farben,
    name: &str,
    farbe: egui::Color32,
    start_ms: u64,
    ist_ich: bool,
) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    let name_fmt = TextFormat::simple(schrift_halbfett(12.0), farbe);
    let leise = TextFormat::simple(schrift(11.5), f.text_faint);
    let zeit = zeit(start_ms);
    if ist_ich {
        job.append(&zeit, 0.0, leise.clone());
        job.append(" · ", 0.0, leise);
        job.append(name, 0.0, name_fmt);
    } else {
        job.append(name, 0.0, name_fmt);
        job.append(" · ", 0.0, leise.clone());
        job.append(&zeit, 0.0, leise);
    }
    job
}
