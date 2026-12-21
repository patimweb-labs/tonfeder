//! Beispielzustände für Vorschaubilder und Oberflächentests — dieselben
//! Szenen wie `tonfeder-snapshot` der Swift-Fassung.

use tonfeder_domain::einstellungen::Einstellungen;
use tonfeder_domain::gespraech::{self, Abschnitt, Gespraech, ANDERE, ICH};
use tonfeder_domain::katalog::{self, Motor};
use tonfeder_domain::mithoeren::{Mitschrift, Programm, Quelle};
use tonfeder_domain::verlauf::{Eintrag, Verlauf, APPLE_EPOCHE};

use crate::modell::{
    Bereich, FreigabeStand, GespraechLauf, GespraechZustand, McpStatus, Modell, MotorStatus, Offen,
    OffenerAbschnitt, Plattform, Statistik, UpdateLage, UpdateSchritt, BALKEN,
};

pub const BRIEF: &str = "Liebe Frau Albrecht,\n\nvielen Dank für Ihre schnelle Rückmeldung. Wie besprochen schicke ich Ihnen die überarbeitete Fassung bis Freitag. Die offenen Punkte zur Gliederung klären wir am besten in einem kurzen Telefonat Anfang nächster Woche.\n\nHerzliche Grüße";

fn verlauf(jetzt: f64) -> Verlauf {
    let e = |text: &str, s: f64, vor: f64| Eintrag {
        id: format!("{text:.8}"),
        text: text.into(),
        seconds: s,
        factor: 60.0,
        date: jetzt - vor - APPLE_EPOCHE,
        spark: vec![0.2, 0.5, 0.3, 0.8, 0.4, 0.6, 0.3, 0.7, 0.5, 0.2, 0.6, 0.4],
    };
    Verlauf {
        eintraege: vec![
            e("Notiz für das Teammeeting: Release auf Donnerstag verschieben, QA braucht noch zwei Tage für die Regressionstests.", 14.0, 120.0),
            e("Einkaufsliste: Hafermilch, Espresso, Zitronen, Basilikum und Backpapier.", 6.0, 7300.0),
            e("Idee für den Blogpost – warum lokale Spracherkennung auf dem Mac endlich gut genug ist.", 9.0, 7700.0),
            e("Rückruf bei der Werkstatt wegen des Termins am Mittwoch.", 4.0, 90_000.0),
        ],
    }
}

fn welle(t: f64) -> Vec<f32> {
    (0..BALKEN)
        .map(|i| {
            let x = i as f64 * 0.55 + t;
            (0.55 + 0.35 * (x.sin() * (x * 0.37).cos())) as f32
        })
        .collect()
}

/// Alle Szenen mit Namen.
pub fn szenen(plattform: Plattform, motor: Motor) -> Vec<(&'static str, Modell, bool)> {
    let jetzt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let mut basis = Modell::neu(plattform, motor, Einstellungen::default(), verlauf(jetzt));
    basis.installiert = katalog::alle(motor).iter().take(1).map(|k| k.id).collect();
    basis.status = MotorStatus::Bereit;
    basis.geraete = vec!["MacBook Pro Mikrofon".into()];
    basis.standardgeraet = Some("MacBook Pro Mikrofon".into());
    basis.ausgaben = vec!["MacBook Pro Lautsprecher".into(), "Externer Monitor".into()];
    basis.aufnahmen_groesse = "12,4 MB".into();

    let mut bereit = basis.clone();
    bereit.pegel = vec![0.0; BALKEN].into();

    let mut fertig = basis.clone();
    fertig.transkript = BRIEF.into();
    fertig.sekunden = 12.4;
    fertig.pegel = welle(0.0).into();
    fertig.statistik = Some(Statistik {
        audio_s: 12.4,
        dekodier_ms: 168.0,
        faktor: 68.0,
    });
    fertig.hinweis = Some("In die Zwischenablage kopiert".into());
    fertig.aktueller_eintrag = Some(basis.verlauf.eintraege[0].id.clone());

    let mut aufnahme = basis.clone();
    aufnahme.bildschirm_aufnahme = true;
    aufnahme.live = true;
    aufnahme.sekunden = 8.0;
    aufnahme.pegel = welle(1.0).into();
    aufnahme.transkript = "Liebe Frau Albrecht, vielen Dank für Ihre schnelle Rück".into();

    let mut erkennt = basis.clone();
    erkennt.erkennt = true;
    erkennt.sekunden = 12.4;
    erkennt.pegel = welle(0.0).into();

    let mut kein = basis.clone();
    kein.installiert.clear();
    kein.status = MotorStatus::Fehlt;

    let mut laden = kein.clone();
    laden.status = MotorStatus::Download {
        anteil: 0.42,
        text: format!(
            "145 von {} MB · 38 MB/s",
            katalog::standard(motor).megabytes()
        ),
    };
    laden.laedt = Some(katalog::standard(motor).id);

    let mut startet = basis.clone();
    startet.status = MotorStatus::Startet {
        stufe: "Übersetzt für die Neural Engine".into(),
        seit_s: 23,
    };

    let mut fehler = basis.clone();
    fehler.status = MotorStatus::StartFehler("CoreML: model compilation failed (-14)".into());

    let mut wahl = fertig.clone();
    wahl.hinweis = None;
    wahl.offen = Offen::ModellKopf;

    let mut problem = bereit.clone();
    problem.problem = Some(crate::modell::Problem {
        text: "Kein Mikrofonzugriff. Erlaube Tonfeder in den Systemeinstellungen › Datenschutz & Sicherheit › Mikrofon.".into(),
        aktion: Some(crate::modell::ProblemAktion::MikrofonEinstellungen),
    });

    let mut einst = fertig.clone();
    einst.hinweis = None;
    einst.offen = Offen::Einstellungen(crate::modell::Reiter::PushToTalk);
    if plattform == Plattform::Linux {
        // Linux: dieselbe Tastenwahl wie auf Mac/Windows (evdev lesbar).
        einst.einstellungen.ptt_an = true;
    }
    let mut einst_freigabe = einst.clone();
    einst_freigabe.einstellungen.ptt_an = true;
    einst_freigabe.ptt_freigabe = false;
    einst_freigabe.linux_freigabe = FreigabeStand::Fehlt;
    let mut einst_neuanmeldung = einst_freigabe.clone();
    einst_neuanmeldung.linux_freigabe = FreigabeStand::Neuanmeldung;
    let mut einst_m = einst.clone();
    einst_m.offen = Offen::Einstellungen(crate::modell::Reiter::Modelle);
    einst_m.einstellungen.modelle_ordner = Some("D:\\KI\\Modelle".into());
    einst_m.modelle_ordner_text = "D:\\KI\\Modelle".into();

    // Allgemein mit Echo-Filter an (Lautsprecher wählbar) und aus (ausgegraut).
    let mut einst_allgemein = fertig.clone();
    einst_allgemein.hinweis = None;
    einst_allgemein.offen = Offen::Einstellungen(crate::modell::Reiter::Allgemein);
    einst_allgemein.einstellungen.echo_filtern = true;
    einst_allgemein.einstellungen.echo_ausgabe = Some("MacBook Pro Lautsprecher".into());
    let mut einst_allgemein_aus = einst_allgemein.clone();
    einst_allgemein_aus.einstellungen.echo_filtern = false;

    // Aktualisierung: bereit zum Einspielen, lädt gerade, nur ein Hinweis.
    let mut einst_update = einst_allgemein.clone();
    einst_update.update = UpdateLage::Verfuegbar {
        fassung: "0.6.0".into(),
        hinweis: None,
    };
    let mut einst_update_laedt = einst_update.clone();
    einst_update_laedt.update = UpdateLage::Arbeit {
        schritt: UpdateSchritt::Laedt,
        anteil: 0.42,
    };
    let mut einst_update_hinweis = einst_update.clone();
    einst_update_hinweis.update = UpdateLage::Verfuegbar {
        fassung: "0.6.0".into(),
        hinweis: Some(tonfeder_domain::aktualisierung::hinweis(
            tonfeder_domain::aktualisierung::Grund::KeinSchreibrecht,
        )),
    };

    let mut einst_mcp = fertig.clone();
    einst_mcp.hinweis = None;
    einst_mcp.offen = Offen::Einstellungen(crate::modell::Reiter::Daten);
    einst_mcp.mcp = McpStatus::Laeuft {
        adresse: tonfeder_domain::mcp::adresse(tonfeder_domain::mcp::PORT),
    };
    let mut einst_mcp_fehler = einst_mcp.clone();
    einst_mcp_fehler.mcp = McpStatus::Fehler(format!(
        "Port {} ist nicht frei.",
        tonfeder_domain::mcp::PORT
    ));

    let mut ptt = fertig.clone();
    ptt.hinweis = None;
    ptt.offen = Offen::PttSchnell;
    ptt.einstellungen.ptt_an = true;
    ptt.einstellungen.ptt_taste = tonfeder_domain::einstellungen::Taste::BefehlRechts;
    ptt.einstellungen.ziel_app = Some("com.apple.Notes".into());
    ptt.einstellungen.ziel_name = Some("Notizen".into());
    ptt.laufende_apps = vec![
        ("Notizen".into(), "com.apple.Notes".into()),
        ("Terminal".into(), "com.apple.Terminal".into()),
    ];

    let mut leer = bereit.clone();
    leer.verlauf = Verlauf::default();

    // Gespräche: Liste, laufend (hell/dunkel), angesehen.
    let mut gespraeche_liste = basis.clone();
    gespraeche_liste.bereich = Bereich::Gespraeche;
    gespraeche_liste.gespraeche = vec![gespraech_bsp(), {
        let mut g = gespraech_bsp();
        g.id = "G2".into();
        g.titel = "Kundentermin Hoffmann".into();
        g.beginn -= 86_400;
        g.dauer = 87_000;
        g
    }];
    gespraeche_liste.gespraech = GespraechZustand::Start;

    let mut lauf = basis.clone();
    lauf.bereich = Bereich::Gespraeche;
    lauf.gespraech = GespraechZustand::Laeuft(GespraechLauf {
        versatz_ms: 0,
        spuren: [0.3, 0.65],
        pausiert: false,
        gespraech: gespraech_bsp(),
        systemton: true,
        systemton_hinweis: None,
        offen: vec![OffenerAbschnitt {
            sprecher_id: ANDERE.into(),
            start_ms: 16_500,
            ende_ms: 18_000,
        }],
        systemton_hoerbar: true,
    });

    let mut angesehen = basis.clone();
    angesehen.bereich = Bereich::Gespraeche;
    angesehen.gespraech = GespraechZustand::Angesehen(gespraech_bsp());

    // Schmales Fenster mit vier erkannten Personen und langem Titel: der Kopf
    // muss umbrechen statt überzulaufen.
    let mut viele = gespraech_bsp();
    viele.titel = "Abstimmung Sprintplanung mit Vertrieb, Support und Entwicklung".into();
    for n in 1..=4 {
        let id = tonfeder_domain::gespraech::person_id(n);
        viele.abschnitte.push(Abschnitt {
            start_ms: 20_000 + n as u64 * 4_000,
            ende_ms: 22_000 + n as u64 * 4_000,
            sprecher_id: id.clone(),
            text: format!(
                "Beitrag von Person {n}, der etwas länger ist, damit die Blase umbricht."
            ),
        });
        viele.sprecher_sicherstellen(&id);
    }
    let mut schmal = basis.clone();
    schmal.bereich = Bereich::Gespraeche;
    schmal.gespraech = GespraechZustand::Angesehen(viele.clone());
    let mut schmal_lauf = basis.clone();
    schmal_lauf.bereich = Bereich::Gespraeche;
    schmal_lauf.gespraech = GespraechZustand::Laeuft(GespraechLauf {
        versatz_ms: 0,
        spuren: [0.3, 0.65],
        pausiert: false,
        gespraech: viele.clone(),
        systemton: true,
        systemton_hinweis: None,
        offen: Vec::new(),
        systemton_hoerbar: false,
    });
    let mut teilnehmer = schmal.clone();
    teilnehmer.offen = Offen::Teilnehmer;

    // Mithören: leer, läuft mit offenem Absatz, pausiert (dunkel), Quellenwahl.
    let chrome = Programm {
        kennung: "com.google.Chrome".into(),
        name: "Google Chrome".into(),
    };
    let mut mith_basis = basis.clone();
    mith_basis.bereich = Bereich::Mithoeren;
    mith_basis.programme = vec![
        chrome.clone(),
        Programm {
            kennung: "com.spotify.client".into(),
            name: "Spotify".into(),
        },
    ];
    mith_basis.mitschriften = vec![mitschrift_bsp(jetzt as u64), {
        let mut m = mitschrift_bsp(jetzt as u64 - 86_400);
        m.id = "M2".into();
        m.titel = "Podcast: Rust in Produktion".into();
        m.quelle = "Spotify".into();
        m.dauer = 2_712_000;
        m
    }];
    let mut mith_leer = mith_basis.clone();
    mith_leer.mitschriften.clear();
    mith_leer.pegel = vec![0.0; BALKEN].into();
    let mut mith_lauf = mith_basis.clone();
    mith_lauf.einstellungen.mithoeren_quelle = Quelle::Programm(chrome);
    mith_lauf.mithoeren.mitschrift = mitschrift_bsp(jetzt as u64);
    mith_lauf.mithoeren.laeuft = true;
    mith_lauf.mithoeren.offen = vec![(64_000, 67_000)];
    mith_lauf.bildschirm_aufnahme = false;
    mith_lauf.pegel = welle(1.3).into();
    let mut mith_pause = mith_lauf.clone();
    mith_pause.mithoeren.laeuft = false;
    mith_pause.mithoeren.offen.clear();
    mith_pause.pegel = welle(0.4).into();
    let mut mith_quelle = mith_pause.clone();
    mith_quelle.offen = Offen::MithoerenQuelle;

    let mut pause = lauf.clone();
    if let GespraechZustand::Laeuft(l) = &mut pause.gespraech {
        l.pausiert = true;
        l.systemton = false;
        l.offen.clear();
    }
    let mut still = lauf.clone();
    if let GespraechZustand::Laeuft(l) = &mut still.gespraech {
        l.systemton_hoerbar = false;
        l.spuren[1] = 0.;
        l.systemton_hinweis =
            tonfeder_domain::gespraech::signalwarnung(12000, true, false).map(str::to_string);
    }
    let mut chronik = gespraeche_liste.clone();
    chronik.offen = Offen::Chronik;
    let mut liste = vec![
        ("45-verlauf", chronik, false),
        ("43-gespraech-pause-schmal", pause, false),
        ("44-gespraech-still-schmal", still, true),
        ("01-bereit", bereit, false),
        ("02-fertig", fertig.clone(), false),
        ("03-aufnahme", aufnahme, false),
        ("04-erkennt", erkennt, false),
        ("05-kein-modell", kein.clone(), false),
        ("06-laden", laden, false),
        ("07-startet", startet, false),
        ("08-fertig-dunkel", fertig, true),
        ("09-kein-modell-dunkel", kein, true),
        ("10-problem", problem, false),
        ("12-startfehler", fehler, false),
        ("13-modellwahl", wahl.clone(), false),
        ("14-modellwahl-dunkel", wahl, true),
        ("15-einstellungen-ptt", einst, false),
        ("16-einstellungen-modelle", einst_m.clone(), false),
        ("17-einstellungen-modelle-dunkel", einst_m, true),
        ("27-einstellungen-allgemein", einst_allgemein, false),
        (
            "28-einstellungen-allgemein-echo-aus",
            einst_allgemein_aus,
            false,
        ),
        ("18-leer", leer, false),
        ("19-ptt-dunkel", ptt.clone(), true),
        ("20-ptt", ptt, false),
        ("21-gespraeche", gespraeche_liste, false),
        ("22-gespraech-laeuft", lauf.clone(), false),
        ("23-gespraech-laeuft-dunkel", lauf, true),
        ("24-gespraech-angesehen", angesehen, false),
        ("29-gespraech-schmal", schmal, true),
        ("30-gespraech-laeuft-schmal", schmal_lauf, true),
        ("31-gespraech-teilnehmer-schmal", teilnehmer, true),
        ("32-einstellungen-mcp", einst_mcp, false),
        ("37-mithoeren-leer", mith_leer, false),
        ("38-mithoeren-laeuft", mith_lauf.clone(), false),
        ("39-mithoeren-laeuft-dunkel", mith_lauf, true),
        ("40-mithoeren-pause-dunkel", mith_pause, true),
        ("41-mithoeren-quelle", mith_quelle.clone(), false),
        ("42-mithoeren-quelle-dunkel", mith_quelle, true),
        ("33-einstellungen-mcp-fehler-dunkel", einst_mcp_fehler, true),
        ("34-einstellungen-update", einst_update, false),
        (
            "35-einstellungen-update-laedt-dunkel",
            einst_update_laedt,
            true,
        ),
        (
            "36-einstellungen-update-hinweis",
            einst_update_hinweis,
            false,
        ),
    ];
    // Die Freigabe-Karte gibt es nur unter Linux (Gruppe „input“).
    if plattform == Plattform::Linux {
        liste.push(("25-freigabe-linux", einst_freigabe, false));
        liste.push(("26-freigabe-linux-neuanmeldung", einst_neuanmeldung, false));
    }
    liste
}

/// Ein Beispiel-Gespräch für die Vorschaubilder.
fn gespraech_bsp() -> Gespraech {
    Gespraech {
        id: "G1".into(),
        titel: "Jour fixe Vertrieb".into(),
        beginn: 1_700_000_000,
        dauer: 240_000,
        quelle: "Alles".into(),
        abschnitte: vec![
            Abschnitt {
                start_ms: 1_200,
                ende_ms: 5_400,
                sprecher_id: ANDERE.into(),
                text: "Gut, dann fangen wir mit dem Release an. Steht der Donnerstag noch?".into(),
            },
            Abschnitt {
                start_ms: 6_000,
                ende_ms: 9_800,
                sprecher_id: ICH.into(),
                text: "Ja, Donnerstag passt.".into(),
            },
            // Lücke 0,3 s < 1,5 s: gehört zur selben Blase.
            Abschnitt {
                start_ms: 10_100,
                ende_ms: 13_500,
                sprecher_id: ICH.into(),
                text: "QA braucht aber noch einen halben Tag für die Filial-Tests.".into(),
            },
            // Lücke 6,5 s ≥ 1,5 s: neue Blase desselben Sprechers.
            Abschnitt {
                start_ms: 20_000,
                ende_ms: 23_000,
                sprecher_id: ICH.into(),
                text: "Und die Doku kommt am Freitag.".into(),
            },
            Abschnitt {
                start_ms: 24_000,
                ende_ms: 28_000,
                sprecher_id: ANDERE.into(),
                text: "Das bekommen wir hin. Ich plane die Tests für Mittwochnachmittag ein."
                    .into(),
            },
        ],
        sprecher: gespraech::standard_sprecher(),
        ..Default::default()
    }
}

/// Eine Mitschrift eines Webinars im Browser.
fn mitschrift_bsp(beginn: u64) -> Mitschrift {
    let mut m = Mitschrift::neu(
        "M1".into(),
        beginn,
        "Webinar: Barrierefreie Formulare".into(),
    );
    m.quelle = "Google Chrome".into();
    m.dauer = 68_000;
    for (s, e, t) in [
        (0, 9_000, "Herzlich willkommen zum Webinar. Heute geht es darum, wie Formulare für alle bedienbar werden – mit Tastatur, Screenreader und auf kleinen Bildschirmen."),
        (9_500, 24_000, "Der wichtigste Punkt zuerst: Jedes Feld braucht ein sichtbares Label. Ein Platzhalter allein reicht nicht, denn er verschwindet, sobald man tippt."),
        (25_000, 41_000, "Fehlermeldungen gehören direkt an das Feld und müssen auch vorgelesen werden. Ein roter Rahmen allein sagt einem Screenreader gar nichts."),
        (42_000, 63_000, "Und schließlich die Reihenfolge: Wer nur mit der Tabulatortaste arbeitet, sollte das Formular in derselben Reihenfolge erleben, in der man es liest."),
    ] {
        m.hinzufuegen(s, e, t);
    }
    m
}
