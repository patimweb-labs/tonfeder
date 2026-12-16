//! Führt Aktionen aus und spricht mit Geräten und Arbeitsthreads. Alles
//! Langsame (Erkennen, Laden, Einfügen) läuft in Threads; die Ergebnisse
//! kommen als `Nachricht` zurück und tragen die Nummer ihrer Aufnahme bzw.
//! ihres Ladevorgangs — was veraltet ist, wird verworfen.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tonfeder_domain::aktualisierung::{self as rechnung, Angebot, AutoSchritt};
use tonfeder_domain::gespraech::{self, Abschnitt, Gespraech};
use tonfeder_domain::katalog::{self, Modell as KModell};
use tonfeder_domain::mithoeren::{self, Mitschrift, Programm, Quelle};
use tonfeder_domain::pausen;
use tonfeder_domain::ptt::{Abbruch as PttAbbruch, Befehl, Ereignis, Ptt};
use tonfeder_domain::text;
use tonfeder_domain::verlauf::{Eintrag, APPLE_EPOCHE};
use tonfeder_erkennung::Stimmerkennung;
use tonfeder_erkennung::{Erkenner, MOTOR};
use tonfeder_kern::aktualisierung;
use tonfeder_kern::aufnahme::{Aufnahme, Unterbrechung, TARGET_RATE};
use tonfeder_kern::laden::{self, Abbruch};
use tonfeder_kern::mitschnitt::{Einzelquelle, Mitschnitt, Segment, Spur};
use tonfeder_kern::system::{self, SystemtonZiel, Tasten, Zustellung};
use tonfeder_kern::{aufraeumen, gespraeche, mitschriften, pfade, protokoll, speicher};
use tonfeder_oberflaeche::egui;
use tonfeder_oberflaeche::thema::{self, Thema};

use crate::aktion::{Aktion, FensterBefehl};
use crate::modell::{
    Bereich, FreigabeStand, GespraechLauf, GespraechZustand, McpStatus, Modell, MotorStatus, Offen,
    OffenerAbschnitt, Plattform, Problem, ProblemAktion, Statistik, UpdateLage, UpdateSchritt,
};

/// Unter so vielen Proben (0,3 s) ist eine Aufnahme ein Versehen.
const MINDESTPROBEN: usize = 4_800;
const AUFNAHMEN_GRENZE: usize = 50;

pub enum Nachricht {
    Fortschritt {
        id: &'static str,
        anteil: f32,
        text: String,
    },
    Geladen {
        id: &'static str,
        ergebnis: Result<(), String>,
    },
    Stufe {
        lauf: u64,
        text: String,
    },
    Gestartet {
        lauf: u64,
        ergebnis: Result<Erkenner, String>,
    },
    Erkannt {
        take: u64,
        ergebnis: Result<String, String>,
        sekunden: f64,
        ms: f64,
        ptt: bool,
        spark: Vec<f32>,
    },
    Live {
        take: u64,
        start: usize,
        text: String,
    },
    Abschnitt {
        take: u64,
        start: usize,
        ende: usize,
        ergebnis: Result<String, String>,
    },
    Zugestellt(Zustellung),
    Datei(Result<(String, f64, f64), String>),
    GespraechAbschnitt {
        lauf: u64,
        /// Kennung der Spur (`ich`/`andere`), unter der der Platzhalter steht.
        spur_id: String,
        /// Erkannte Person (`person-n`) oder wie `spur_id`.
        sprecher_id: String,
        start_ms: u64,
        ende_ms: u64,
        ergebnis: Result<String, String>,
    },
    /// Ein erkannter Abschnitt beim Mithören. Er gehört zur Mitschrift mit
    /// dieser Kennung — auch wenn inzwischen eine andere gezeigt wird; ist sie
    /// gelöscht, fällt er weg.
    MithoerenAbschnitt {
        mitschrift: String,
        start_ms: u64,
        ende_ms: u64,
        ergebnis: Result<String, String>,
    },
    /// Die Programme, die gerade Ton abspielen, mit der Nummer der Abfrage.
    Programme {
        lauf: u64,
        liste: Vec<Programm>,
    },
    /// Vom Selbst-Aktualisieren, mit der Nummer seines Laufs.
    Update {
        lauf: u64,
        meldung: UpdateMeldung,
    },
}

pub enum UpdateMeldung {
    Angebot(Result<Angebot, String>),
    Anteil(f32),
    Prueft,
    Eingespielt(Result<aktualisierung::Ergebnis, String>),
}

/// Erste Prüfung nach dem Start, Bestätigung der neuen Fassung, Takt der Automatik.
const UPDATE_ERSTE: Duration = Duration::from_secs(30);
const UPDATE_BESTAETIGEN: Duration = Duration::from_secs(10);
const UPDATE_AUTO_TAKT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Live {
    /// Probenindex, an dem der offene Abschnitt beginnt (letzter Festpunkt).
    start: usize,
    /// Fester Text aller abgeschlossenen Abschnitte.
    fest: String,
    /// Live-Text des offenen Abschnitts (ab `start`).
    frisch: String,
    /// Eine Erkennung (live oder Abschnitt) läuft gerade.
    beschaeftigt: bool,
    /// Zuletzt wurde hier eine Live-Erkennung angestoßen.
    letzte: Option<Instant>,
    /// Zuletzt wurden hier Pausen geprüft.
    pause_geprueft: Option<Instant>,
    /// Eine Abschnitts-Erkennung ist fehlgeschlagen: dann nichts mehr
    /// festschreiben, bis die Aufnahme endet (beim Beenden wird der Rest
    /// einschließlich dieses Abschnitts erkannt).
    fehler: bool,
    stumm_geprueft: bool,
}

pub struct App {
    pub m: Modell,
    tx: Sender<Nachricht>,
    rx: Receiver<Nachricht>,
    erkenner: Option<Erkenner>,
    lauf: u64,
    abbruch: Option<Abbruch>,
    aufnahme: Option<Aufnahme>,
    take: u64,
    ptt_take: bool,
    live: Live,
    spark: Vec<f32>,
    ptt: Ptt,
    tasten: Option<(Tasten, tonfeder_domain::einstellungen::Taste)>,
    tasten_tx: Sender<Ereignis>,
    tasten_rx: Receiver<Ereignis>,
    befehle: Receiver<String>,
    start: Instant,
    hinweis_bis: Option<Instant>,
    startet_seit: Option<Instant>,
    letzte_pruefung: Instant,
    letzter_waechter: Instant,
    letzte_aufraeumung: Instant,
    ctx: egui::Context,
    thema: Thema,
    bild_angefordert: bool,
    datei_erledigt: bool,
    welle_zuletzt: Option<Instant>,
    welle_glatt: f32,
    anzeige: Option<system::Anzeige>,
    anzeige_versucht: bool,
    tasten_gesehen: bool,
    lauscher: Option<(
        system::Lauscher,
        Receiver<Option<tonfeder_domain::einstellungen::Taste>>,
    )>,
    probe_schritt: usize,
    leiste: Option<system::Leiste>,
    beenden_angefordert: bool,
    leiste_aufnahme: bool,
    mitschnitt: Option<Mitschnitt>,
    gespraech_lauf: u64,
    gespraech_tx: Option<Sender<(u64, Segment)>>,
    letzte_gespraech_sicherung: Instant,
    /// Der laufende Mitschnitt beim Mithören.
    mithoer: Option<Mitschnitt>,
    /// Erkennungs-Warteschlange fürs Mithören: (Kennung der Mitschrift, Abschnitt).
    mithoer_tx: Option<Sender<(String, Segment)>>,
    /// Die Erkennungsfäden von Gespräch und Mithören, auch abgelöste, die
    /// noch ihre Warteschlange abarbeiten. Beim Beenden wird auf sie gewartet.
    arbeiter: Vec<std::thread::JoinHandle<()>>,
    /// So viel war schon gehört, als dieser Lauf begann (ms): neue Abschnitte
    /// schließen zeitlich an.
    mithoer_versatz: u64,
    letzte_mithoer_sicherung: Instant,
    programme_lauf: u64,
    /// Der lokale MCP-Server, solange er läuft.
    mcp: Option<tonfeder_kern::mcp::McpServer>,
    /// Selbst-Aktualisieren: Nummer des Laufs (veraltete Meldungen fallen weg),
    /// letztes Angebot, nächste Prüfung, nächster Blick der Automatik.
    update_lauf: u64,
    update_angebot: Option<Angebot>,
    /// Eingespielt, aber noch nicht neu gestartet (es läuft eine Aufnahme).
    update_fertig: Option<aktualisierung::Ergebnis>,
    update_naechste: Instant,
    update_auto: Instant,
    update_bestaetigt: bool,
    /// Das Fenster ist versteckt (Symbol in der Leiste): nach einem Update
    /// startet die neue Fassung ebenso.
    versteckt: bool,
    /// Linux: Antwort der Passwortabfrage (pkexec läuft nebenher).
    freigabe_rx: Option<Receiver<Result<(), String>>>,
}

impl App {
    pub fn neu(ctx: &egui::Context, plattform: Plattform) -> Self {
        tonfeder_oberflaeche::einrichten(ctx);
        // Einmalig: alte Ordner und Autostart-Einträge aus der DictaFlow-Zeit
        // übernehmen, bevor Einstellungen und Verlauf geladen werden.
        tonfeder_kern::pfade::alte_ordner_uebernehmen();
        tonfeder_kern::system::autostart_uebernehmen();
        let erster_start = !tonfeder_kern::pfade::einstellungen().exists();
        let mut einstellungen = speicher::einstellungen_laden();
        let vorher = einstellungen.modell.clone();
        einstellungen.modell_bereinigen(MOTOR);
        if erster_start {
            // Nur Windows kommt ohne Freigabe aus (Mac: Bedienungshilfen,
            // Linux: Dialog des Desktops, der erst beim Einschalten kommt).
            einstellungen.erster_start(plattform != Plattform::Windows);
            speicher::einstellungen_sichern(&einstellungen);
        } else if einstellungen.modell != vorher {
            speicher::einstellungen_sichern(&einstellungen);
        }
        modellordner_anwenden(&einstellungen);
        let verlauf = speicher::verlauf_laden();
        let mut m = Modell::neu(plattform, MOTOR, einstellungen, verlauf);
        let (tx, rx) = channel();
        let (tasten_tx, tasten_rx) = channel();
        let (befehl_tx, befehle) = channel();
        let c = ctx.clone();
        if !tonfeder_kern::einzeln::horchen(befehl_tx, Arc::new(move || c.request_repaint())) {
            // Zwei gleichzeitig gestartete Instanzen: die zweite gibt auf und
            // holt die erste nach vorn. Sonst setzen beide Tastenhaken, und der
            // zuletzt gesetzte verschluckt die Taste für die sichtbare App.
            for _ in 0..20 {
                if tonfeder_kern::einzeln::senden("zeigen") {
                    protokoll!("einzeln: läuft schon, beende diese Instanz");
                    std::process::exit(0);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        m.ptt_freigabe = system::freigabe();
        m.portal = system::portal_stand();
        m.linux_freigabe = if m.plattform == Plattform::Linux && m.ptt_freigabe {
            FreigabeStand::Bereit
        } else {
            FreigabeStand::Fehlt
        };
        let mut app = Self {
            m,
            tx,
            rx,
            erkenner: None,
            lauf: 0,
            abbruch: None,
            aufnahme: None,
            take: 0,
            ptt_take: false,
            live: Live::default(),
            spark: Vec::new(),
            ptt: Ptt::default(),
            tasten: None,
            tasten_tx,
            tasten_rx,
            befehle,
            start: Instant::now(),
            hinweis_bis: None,
            startet_seit: None,
            letzte_pruefung: Instant::now(),
            letzter_waechter: Instant::now(),
            letzte_aufraeumung: Instant::now(),
            ctx: ctx.clone(),
            thema: Thema::Hell,
            bild_angefordert: false,
            datei_erledigt: false,
            welle_zuletzt: None,
            welle_glatt: 0.0,
            anzeige: None,
            anzeige_versucht: false,
            tasten_gesehen: false,
            lauscher: None,
            probe_schritt: 0,
            leiste: None,
            beenden_angefordert: false,
            leiste_aufnahme: false,
            mitschnitt: None,
            gespraech_lauf: 0,
            gespraech_tx: None,
            letzte_gespraech_sicherung: Instant::now(),
            mithoer: None,
            mithoer_tx: None,
            arbeiter: Vec::new(),
            update_fertig: None,
            mithoer_versatz: 0,
            letzte_mithoer_sicherung: Instant::now(),
            programme_lauf: 0,
            mcp: None,
            update_lauf: 0,
            update_angebot: None,
            update_naechste: Instant::now() + UPDATE_ERSTE,
            update_auto: Instant::now() + UPDATE_ERSTE,
            update_bestaetigt: false,
            versteckt: false,
            freigabe_rx: None,
        };
        app.leiste = system::Leiste::neu(app.wecker());
        app.m.leiste = app.leiste.is_some();
        // Nach einem Update aus der Leiste heraus startet Tonfeder versteckt
        // (main.rs); ohne Symbol in der Leiste muss das Fenster doch kommen.
        if std::env::args().any(|a| a == aktualisierung::VERSTECKT) {
            if app.leiste.is_some() && system::fenster_versteckbar() {
                app.versteckt = true;
                system::im_dock(false);
            } else {
                app.fenster_zeigen(ctx);
            }
        }
        app.m.beim_anmelden = system::beim_anmelden();
        app.geraete_lesen();
        app.installiert_lesen();
        app.alte_modelle_lesen();
        app.gespraeche_lesen();
        app.mitschriften_lesen();
        app.mcp_anwenden();
        app.motor_starten();
        system::rohe_eingabe_abmelden();
        app.tasten_pruefen();
        protokoll!("start: {} {:?}", env!("CARGO_PKG_VERSION"), MOTOR);
        // Entwicklerhilfe (CI-Probe): `TONFEDER_TASTE_AUFNEHMEN=1` startet
        // gleich das Aufnehmen einer neuen Push-to-Talk-Taste.
        if std::env::var_os("TONFEDER_TASTE_AUFNEHMEN").is_some() {
            app.aktion_ausfuehren(Aktion::TasteAufnehmen(true), ctx);
        }
        app.aufraeumen();
        app
    }

    fn wecker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let c = self.ctx.clone();
        Arc::new(move || c.request_repaint())
    }

    // MARK: Einstellungen und Geräte

    fn sichern(&self) {
        speicher::einstellungen_sichern(&self.m.einstellungen);
    }

    fn geraete_lesen(&mut self) {
        self.m.geraete = tonfeder_kern::aufnahme::geraete();
        self.m.standardgeraet = tonfeder_kern::aufnahme::standardgeraet();
        self.m.ausgaben = tonfeder_kern::system::ausgabegeraete();
    }

    fn installiert_lesen(&mut self) {
        self.m.installiert = katalog::alle(MOTOR)
            .iter()
            .filter(|k| laden::vollstaendig(k, &pfade::modell(k.ordner)))
            .map(|k| k.id)
            .collect();
    }

    /// Alte Modellordner ermitteln (Name, Bytes) und ihre Größe als Anzeige.
    /// Nur im Standardordner: ein selbst gewählter Ordner kann fremde Ordner
    /// enthalten, die Tonfeder nie zum Löschen anbieten darf.
    fn alte_modelle_lesen(&mut self) {
        self.m.modelle_ordner_text = pfade::modelle().display().to_string();
        self.m.alte_modelle = if self.m.einstellungen.modelle_ordner.is_some() {
            Vec::new()
        } else {
            laden::alte_modelle(MOTOR, &pfade::modelle())
        };
        let gesamt: u64 = self.m.alte_modelle.iter().map(|(_, b)| b).sum();
        self.m.alte_modelle_text = if gesamt == 0 {
            String::new()
        } else if gesamt >= 1_000_000_000 {
            format!("{:.1} GB", gesamt as f64 / 1e9).replace('.', ",")
        } else {
            format!("{:.0} MB", gesamt as f64 / 1e6)
        };
    }

    fn hinweis(&mut self, text: &str) {
        self.m.hinweis = Some(text.into());
        self.hinweis_bis = Some(Instant::now() + Duration::from_millis(2200));
    }

    fn problem(&mut self, text: impl Into<String>, aktion: Option<ProblemAktion>) {
        let text = text.into();
        protokoll!("problem: {text}");
        self.m.problem = Some(Problem { text, aktion });
    }

    // MARK: Modell

    /// Startet das gewählte Modell, wenn es da ist (prüft eine ältere
    /// Installation einmal nach). Ein neuer Lauf macht alte Ergebnisse ungültig.
    fn motor_starten(&mut self) {
        let k = self.m.modell();
        self.erkenner = None;
        self.arbeiter_freigeben();
        if !self.m.ist_installiert(k) {
            self.m.status = MotorStatus::Fehlt;
            return;
        }
        self.lauf += 1;
        let lauf = self.lauf;
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let ordner = pfade::modell(k.ordner);
        self.m.status = MotorStatus::Startet {
            stufe: String::new(),
            seit_s: 0,
        };
        self.startet_seit = Some(Instant::now());
        std::thread::Builder::new()
            .name("modell-start".into())
            .spawn(move || {
                let melden = |text: &str| {
                    let _ = tx.send(Nachricht::Stufe {
                        lauf,
                        text: text.into(),
                    });
                    wecken();
                };
                if !laden::geprueft(k, &ordner) {
                    melden("Prüfsummen werden kontrolliert");
                    if let Err(f) = laden::nachpruefen(k, &ordner) {
                        let _ = tx.send(Nachricht::Gestartet {
                            lauf,
                            ergebnis: Err(f.to_string()),
                        });
                        wecken();
                        return;
                    }
                }
                let t = Instant::now();
                let ergebnis = Erkenner::laden(k, &ordner, &mut |stufe, wert| {
                    let text = match wert {
                        Some(w) => format!("{stufe} · {} %", (w * 100.0) as u32),
                        None => stufe.to_string(),
                    };
                    melden(&text);
                })
                .map_err(|f| f.to_string());
                protokoll!(
                    "modell: {} gestartet in {:.1} s ({})",
                    k.id,
                    t.elapsed().as_secs_f32(),
                    ergebnis.is_ok()
                );
                let _ = tx.send(Nachricht::Gestartet { lauf, ergebnis });
                wecken();
            })
            .ok();
    }

    fn modell_waehlen(&mut self, id: &'static str) {
        if !self.m.darf_wechseln() || self.m.einstellungen.modell == id {
            if self.m.einstellungen.modell == id
                && self.m.ist_installiert(self.m.modell())
                && !self.m.bereit()
            {
                self.motor_starten();
            }
            return;
        }
        self.m.einstellungen.modell = id.into();
        self.sichern();
        self.motor_starten();
    }

    /// Wechselt den Modellordner. Liegt das gewählte Modell dort, startet es
    /// von da; sonst wird es dorthin neu geladen.
    fn modellordner_setzen(&mut self, ordner: Option<String>) {
        if self.m.laedt.is_some() || !self.m.darf_wechseln() {
            self.hinweis("Erst den Download oder Start abwarten");
            return;
        }
        if self.m.einstellungen.modelle_ordner == ordner {
            return;
        }
        self.m.einstellungen.modelle_ordner = ordner;
        self.sichern();
        modellordner_anwenden(&self.m.einstellungen);
        protokoll!("modell: Ordner {}", pfade::modelle().display());
        self.installiert_lesen();
        self.alte_modelle_lesen();
        if self.m.ist_installiert(self.m.modell()) {
            self.motor_starten();
        } else {
            self.erkenner = None;
            self.arbeiter_freigeben();
            self.m.status = MotorStatus::Fehlt;
            self.modell_laden();
        }
    }

    fn modell_laden(&mut self) {
        let k: &'static KModell = self.m.modell();
        if self.m.laedt.is_some() {
            return;
        }
        let abbruch = Abbruch::default();
        self.abbruch = Some(abbruch.clone());
        self.m.laedt = Some(k.id);
        self.m.status = MotorStatus::Download {
            anteil: 0.0,
            text: "Verbinde …".into(),
        };
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let ordner = pfade::modell(k.ordner);
        std::thread::Builder::new()
            .name("download".into())
            .spawn(move || {
                let start = Instant::now();
                let mut zuletzt = Instant::now() - Duration::from_secs(1);
                let ergebnis = laden::laden(k, &ordner, &abbruch, &mut |f| {
                    if zuletzt.elapsed() < Duration::from_millis(120) && f.fertig < f.gesamt {
                        return;
                    }
                    zuletzt = Instant::now();
                    let rate = f.fertig as f64 / start.elapsed().as_secs_f64().max(0.1) / 1e6;
                    let text = if f.datei == "Prüfsummen" {
                        "Prüfsummen werden kontrolliert".to_string()
                    } else {
                        format!(
                            "{} von {} MB · {:.0} MB/s",
                            f.fertig / 1_000_000,
                            f.gesamt / 1_000_000,
                            rate
                        )
                    };
                    let _ = tx.send(Nachricht::Fortschritt {
                        id: k.id,
                        anteil: f.anteil(),
                        text,
                    });
                    wecken();
                })
                .map_err(|f| f.to_string());
                let _ = tx.send(Nachricht::Geladen { id: k.id, ergebnis });
                wecken();
            })
            .ok();
    }

    // MARK: Aufnahme

    fn umschalten(&mut self, ptt: bool) {
        if self.aufnahme.is_some() {
            self.beenden();
        } else {
            self.starten(ptt);
        }
    }

    fn starten(&mut self, ptt: bool) {
        if self.mithoer.is_some() {
            if !ptt {
                self.hinweis("Gerade läuft Mithören – erst pausieren.");
            }
            return;
        }
        if !self.m.bereit() || self.m.erkennt || self.aufnahme.is_some() {
            if !self.m.bereit() && !ptt {
                self.hinweis("Das Modell ist noch nicht bereit.");
            }
            return;
        }
        match Aufnahme::starten(
            self.m.einstellungen.mikrofon.as_deref(),
            self.m.einstellungen.echo_filtern,
            self.m.einstellungen.echo_ausgabe.as_deref(),
        ) {
            Ok(a) => {
                self.take += 1;
                self.aufnahme = Some(a);
                self.ptt_take = ptt;
                self.live = Live::default();
                self.spark.clear();
                self.welle_zuletzt = None;
                self.welle_glatt = 0.0;
                self.m.bildschirm_aufnahme = true;
                self.m.ptt_gehalten = ptt;
                self.m.live = true;
                self.m.transkript.clear();
                self.m.bearbeiten = false;
                self.m.statistik = None;
                self.m.aktueller_eintrag = None;
                self.m.sekunden = 0.0;
                self.m.problem = None;
                self.m.offen = Offen::Nichts;
                if self.m.einstellungen.ton {
                    system::ton(true);
                }
            }
            Err(f) => {
                self.problem(f.to_string(), Some(ProblemAktion::MikrofonEinstellungen));
                self.ptt.zuruecksetzen();
            }
        }
    }

    fn verwerfen(&mut self, still: bool) {
        if let Some(a) = self.aufnahme.take() {
            drop(a.beenden());
        }
        self.take += 1;
        self.m.bildschirm_aufnahme = false;
        self.m.ptt_gehalten = false;
        self.m.live = false;
        self.m.transkript.clear();
        self.m.sekunden = 0.0;
        if !still {
            self.hinweis("Aufnahme verworfen");
        }
    }

    fn beenden(&mut self) {
        let Some(a) = self.aufnahme.take() else {
            return;
        };
        let t = Instant::now();
        let proben = a.beenden();
        let ms = t.elapsed().as_millis();
        if ms > 30 {
            protokoll!("langsam: {ms} ms beim Beenden des Audiostroms");
        }
        let ptt = self.ptt_take;
        self.m.bildschirm_aufnahme = false;
        self.m.ptt_gehalten = false;
        self.m.live = false;
        if self.m.einstellungen.ton && proben.len() >= MINDESTPROBEN {
            system::ton(false);
        }
        if proben.len() < MINDESTPROBEN {
            self.take += 1;
            self.m.transkript.clear();
            if !ptt {
                self.hinweis("Aufnahme zu kurz");
            }
            return;
        }
        let Some(e) = self.erkenner.clone() else {
            return;
        };
        self.m.erkennt = true;
        self.m.transkript.clear();
        let take = self.take;
        // Nur der offene Rest ab dem letzten Festpunkt wird erkannt; die
        // festgeschriebenen Abschnitte stehen schon in `live.fest`.
        let rest_start = self.live.start.min(proben.len());
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let sekunden = proben.len() as f64 / TARGET_RATE as f64;
        let behalten = self.m.einstellungen.aufnahmen_behalten;
        let spark = verdichten(&self.spark, 12);
        std::thread::Builder::new()
            .name("erkennen".into())
            .spawn(move || {
                let t = Instant::now();
                let ergebnis = e.erkennen(&proben[rest_start..]).map_err(|f| f.to_string());
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let _ = tx.send(Nachricht::Erkannt {
                    take,
                    ergebnis,
                    sekunden,
                    ms,
                    ptt,
                    spark,
                });
                wecken();
                if behalten {
                    aufnahme_sichern(&proben);
                }
            })
            .ok();
    }

    /// Pegel, Uhr, Unterbrechungen und das Live-Transkript, jedes Bild.
    fn aufnahme_takt(&mut self) {
        // Fehlte das gewählte Mikrofon, sagen, womit stattdessen aufgenommen wird.
        if let Some(name) = self.aufnahme.as_ref().and_then(|a| a.ersatz()) {
            let gewaehlt = self.m.einstellungen.mikrofon.clone().unwrap_or_default();
            self.hinweis(&format!(
                "{gewaehlt} ist gerade nicht da, aufgenommen wird mit {name}"
            ));
        }
        let Some(a) = &self.aufnahme else { return };
        if let Some(f) = a.fehler() {
            self.verwerfen(true);
            self.problem(f, Some(ProblemAktion::MikrofonEinstellungen));
            return;
        }
        let Some(a) = &self.aufnahme else { return };
        let pegel = a.pegel();
        let sekunden = a.sekunden();
        let unterbrechung = a.unterbrechung();
        let anzahl = a.anzahl();
        // Die Welle läuft im Takt des Audios, nicht der Bildrate: ein Balken je
        // 43 ms (wie ein Audiopuffer der Swift-Fassung), sonst rast sie auf
        // 120-Hz-Bildschirmen. Schnell hoch, langsam runter — wie ein Pegelmesser.
        let schritt = Duration::from_millis(43);
        let jetzt = Instant::now();
        let faellig_seit = self.welle_zuletzt.get_or_insert(jetzt);
        if jetzt.duration_since(*faellig_seit) >= schritt {
            *faellig_seit += schritt;
            if jetzt.duration_since(*faellig_seit) > schritt * 4 {
                *faellig_seit = jetzt; // nach einer Pause nicht nachholen
            }
            let alt = self.welle_glatt;
            self.welle_glatt = if pegel > alt {
                alt + (pegel - alt) * 0.45
            } else {
                alt + (pegel - alt) * 0.16
            };
            self.m.pegel_schieben(self.welle_glatt);
            self.spark.push(self.welle_glatt);
        }
        self.m.sekunden = sekunden;
        // macOS liefert ohne Mikrofonfreigabe reine Nullen statt eines Fehlers.
        // Einmal je Aufnahme prüfen: die ganze Aufnahme zu durchsuchen kostet.
        let pruefen = sekunden > 1.5 && !self.live.stumm_geprueft;
        if pruefen {
            self.live.stumm_geprueft = true;
        }
        if pruefen && a.stumm() {
            self.verwerfen(true);
            // Nur Nullen heißt auf dem Mac oft „keine Freigabe“, aber nicht
            // immer: während macOS Audiogeräte neu anmeldet, kommt auch mit
            // Freigabe kurz nichts an. Deshalb die Freigabe wirklich fragen.
            let text = if tonfeder_kern::system::mikrofon_erlaubt() == Some(false) {
                "Vom Mikrofon kommt nichts an. Erlaube Tonfeder in den Systemeinstellungen › Datenschutz & Sicherheit › Mikrofon."
            } else {
                "Vom Mikrofon kommt nur Stille. Wurde gerade ein Audiogerät gewechselt? Dann einfach nochmal aufnehmen, sonst prüfen, ob es stummgeschaltet ist."
            };
            self.problem(text, Some(ProblemAktion::MikrofonEinstellungen));
            return;
        }
        if let Some(u) = unterbrechung {
            // Was bis hierhin gesagt wurde, wird übernommen.
            self.beenden();
            self.problem(
                u.text(),
                (u == Unterbrechung::GeraetWeg).then_some(ProblemAktion::MikrofonEinstellungen),
            );
            return;
        }
        if self.live.beschaeftigt {
            return;
        }
        let Some(e) = self.erkenner.clone() else {
            return;
        };
        // Erst prüfen, ob sich ein Abschnitt an einer Sprechpause festschreiben
        // lässt: dann wird genau dieser Abschnitt einmal endgültig erkannt.
        let pause_faellig = self
            .live
            .pause_geprueft
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if pause_faellig && anzahl >= self.live.start + 8_000 {
            self.live.pause_geprueft = Some(Instant::now());
            if !self.live.fehler {
                let stueck = a.stueck(self.live.start);
                if let Some(bei) = pausen::schnitt(&stueck) {
                    let abschnitt = stueck[..bei].to_vec();
                    let start = self.live.start;
                    let ende = self.live.start + bei;
                    let take = self.take;
                    let tx = self.tx.clone();
                    let wecken = self.wecker();
                    let e = e.clone();
                    let gestartet = std::thread::Builder::new()
                        .name("abschnitt".into())
                        .spawn(move || {
                            let t = Instant::now();
                            let ergebnis = e.erkennen(&abschnitt).map_err(|f| f.to_string());
                            protokoll!(
                                "abschnitt: {:.1} s Audio in {} ms ({})",
                                abschnitt.len() as f64 / TARGET_RATE as f64,
                                t.elapsed().as_millis(),
                                if ergebnis.is_ok() { "ok" } else { "fehler" }
                            );
                            let _ = tx.send(Nachricht::Abschnitt {
                                take,
                                start,
                                ende,
                                ergebnis,
                            });
                            wecken();
                        })
                        .is_ok();
                    if gestartet {
                        self.live.beschaeftigt = true;
                        return;
                    }
                }
            }
        }
        // Sonst der gewohnte Live-Takt.
        let faellig = self
            .live
            .letzte
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500));
        if !faellig || anzahl < self.live.start + 8_000 {
            return;
        }
        let stueck = a.stueck(self.live.start);
        let start = self.live.start;
        let take = self.take;
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let gestartet = std::thread::Builder::new()
            .name("live".into())
            .spawn(move || {
                let t = Instant::now();
                let text = e.erkennen(&stueck).unwrap_or_default();
                protokoll!(
                    "live: {:.1} s Audio in {} ms",
                    stueck.len() as f64 / TARGET_RATE as f64,
                    t.elapsed().as_millis()
                );
                let _ = tx.send(Nachricht::Live { take, start, text });
                wecken();
            })
            .is_ok();
        if gestartet {
            self.live.beschaeftigt = true;
            self.live.letzte = Some(Instant::now());
        }
    }

    // MARK: Selbst aktualisieren

    /// Prüfen nach Plan, die neue Fassung bestätigen, die Automatik anstoßen.
    fn update_takt(&mut self, ctx: &egui::Context) {
        if std::env::var_os("TONFEDER_UPDATE").is_some_and(|w| w == "aus") {
            return;
        }
        let jetzt = Instant::now();
        if self.update_fertig.is_some() {
            self.update_neustart();
        } else if !self.update_bestaetigt && self.start.elapsed() >= UPDATE_BESTAETIGEN {
            self.update_bestaetigt = true;
            aktualisierung::bestaetigen(&pfade::daten(), &aktualisierung::Aufstellung::dieses());
        }
        if jetzt >= self.update_naechste {
            let streuung = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos() as u64 % 1800);
            self.update_naechste =
                jetzt + Duration::from_secs(rechnung::ABSTAND_H * 3600 + streuung);
            self.update_suchen();
        }
        if jetzt >= self.update_auto {
            self.update_auto = jetzt + UPDATE_AUTO_TAKT;
            self.update_automatik();
        }
        let bis = self.update_naechste.min(self.update_auto);
        ctx.request_repaint_after(bis.saturating_duration_since(jetzt));
    }

    fn update_arbeitet(&self) -> bool {
        matches!(
            self.m.update,
            UpdateLage::Sucht | UpdateLage::Arbeit { .. } | UpdateLage::Neustart { .. }
        )
    }

    /// Nichts in Arbeit, was ein Neustart unterbräche.
    fn muessig(&self) -> bool {
        !self.m.beschaeftigt()
            && self.aufnahme.is_none()
            && self.mitschnitt.is_none()
            && self.mithoer.is_none()
            && self.m.laedt.is_none()
            && !matches!(self.m.gespraech, GespraechZustand::Laeuft(_))
    }

    fn update_suchen(&mut self) {
        if self.update_arbeitet() {
            return;
        }
        self.update_lauf += 1;
        let lauf = self.update_lauf;
        self.m.update = UpdateLage::Sucht;
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let _ = std::thread::Builder::new()
            .name("update-suchen".into())
            .spawn(move || {
                let aufstellung = aktualisierung::Aufstellung::dieses();
                let ergebnis =
                    aktualisierung::angebot_holen(&aktualisierung::basis(), &aufstellung)
                        .map_err(|f| f.to_string());
                let _ = tx.send(Nachricht::Update {
                    lauf,
                    meldung: UpdateMeldung::Angebot(ergebnis),
                });
                wecken();
            });
    }

    fn update_automatik(&mut self) {
        let Some(angebot @ Angebot::Bereit { fassung, .. }) = &self.update_angebot else {
            return;
        };
        if self.update_arbeitet() {
            return;
        }
        let versuche = aktualisierung::versuche(&pfade::daten(), *fassung);
        let schritt = rechnung::auto_schritt(
            angebot,
            self.m.einstellungen.auto_update,
            self.muessig(),
            versuche,
        );
        if schritt == AutoSchritt::Einspielen {
            protokoll!(
                "update: spiele {fassung} automatisch ein (Versuch {})",
                versuche + 1
            );
            self.update_einspielen(true);
        }
    }

    fn update_einspielen(&mut self, automatisch: bool) {
        let Some(Angebot::Bereit {
            fassung,
            paket,
            sha256,
        }) = self.update_angebot.clone()
        else {
            return;
        };
        if self.update_arbeitet() || !self.muessig() {
            return;
        }
        let daten = pfade::daten();
        if automatisch {
            // Vor dem Tausch zählen: auch ein Absturz der neuen Fassung zählt.
            if let Err(f) = aktualisierung::versuch_zaehlen(&daten, fassung) {
                protokoll!("update: Versuch nicht gezählt: {f}");
                return;
            }
        }
        self.update_lauf += 1;
        let lauf = self.update_lauf;
        self.m.update = UpdateLage::Arbeit {
            schritt: UpdateSchritt::Laedt,
            anteil: 0.0,
        };
        let tx = self.tx.clone();
        let wecken = self.wecker();
        let _ = std::thread::Builder::new()
            .name("update-einspielen".into())
            .spawn(move || {
                let melde = |meldung| {
                    let _ = tx.send(Nachricht::Update { lauf, meldung });
                    wecken();
                };
                let ordner = daten.join("Updates");
                let mut zuletzt = -1i32;
                let ergebnis = aktualisierung::laden(
                    &aktualisierung::basis(),
                    fassung,
                    &paket,
                    &sha256,
                    &ordner,
                    &mut |anteil| {
                        let prozent = (anteil * 100.0) as i32;
                        if prozent != zuletzt {
                            zuletzt = prozent;
                            melde(UpdateMeldung::Anteil(anteil));
                        }
                    },
                )
                .and_then(|datei| {
                    melde(UpdateMeldung::Prueft);
                    aktualisierung::einspielen(
                        &aktualisierung::Aufstellung::dieses(),
                        &datei,
                        &ordner.join("arbeit"),
                        &daten,
                        &aktualisierung::selbsttest,
                    )
                })
                .map_err(|f| f.to_string());
                melde(UpdateMeldung::Eingespielt(ergebnis));
            });
    }

    fn update_meldung(&mut self, meldung: UpdateMeldung) {
        match meldung {
            UpdateMeldung::Angebot(Ok(angebot)) => {
                self.m.update = match &angebot {
                    Angebot::Aktuell => UpdateLage::Aktuell,
                    Angebot::Bereit { fassung, .. } => UpdateLage::Verfuegbar {
                        fassung: fassung.to_string(),
                        hinweis: None,
                    },
                    Angebot::Hinweis { fassung, grund } => UpdateLage::Verfuegbar {
                        fassung: fassung.to_string(),
                        hinweis: Some(rechnung::hinweis(*grund)),
                    },
                };
                if self.update_angebot.as_ref() != Some(&angebot) {
                    protokoll!("update: {:?}", self.m.update);
                }
                self.update_angebot = Some(angebot);
                // Die Automatik sieht sofort nach, nicht erst im nächsten Takt.
                self.update_auto = Instant::now();
            }
            UpdateMeldung::Angebot(Err(f)) => {
                protokoll!("update: Prüfen gescheitert: {f}");
                self.m.update = UpdateLage::Fehler(format!("Prüfen gescheitert: {f}"));
            }
            UpdateMeldung::Anteil(anteil) => {
                self.m.update = UpdateLage::Arbeit {
                    schritt: UpdateSchritt::Laedt,
                    anteil,
                };
            }
            UpdateMeldung::Prueft => {
                self.m.update = UpdateLage::Arbeit {
                    schritt: UpdateSchritt::Prueft,
                    anteil: 1.0,
                };
            }
            UpdateMeldung::Eingespielt(Err(f)) => {
                protokoll!("update: Einspielen gescheitert: {f}");
                self.m.update = UpdateLage::Fehler(f);
            }
            UpdateMeldung::Eingespielt(Ok(ergebnis)) => {
                let fassung = match &self.update_angebot {
                    Some(Angebot::Bereit { fassung, .. }) => fassung.to_string(),
                    _ => String::new(),
                };
                self.m.update = UpdateLage::Neustart { fassung };
                self.update_fertig = Some(ergebnis);
                self.update_neustart();
            }
        }
    }

    /// Startet die eingespielte Fassung — aber nie mitten in einer Aufnahme,
    /// die während des Ladens begonnen hat: dann versucht es der nächste Takt.
    fn update_neustart(&mut self) {
        if !self.muessig() {
            return;
        }
        let Some(ergebnis) = self.update_fertig.take() else {
            return;
        };
        self.abschliessen();
        // Port und Socket frei machen, dann die neue Fassung starten.
        self.mcp = None;
        self.sichern();
        if let Err(f) = aktualisierung::neu_starten(&ergebnis, self.versteckt) {
            protokoll!("update: Neustart gescheitert: {f}");
            self.m.update = UpdateLage::Fehler(f.to_string());
            self.mcp_anwenden();
        }
    }

    // MARK: Nachrichten

    fn nachricht(&mut self, n: Nachricht) {
        match n {
            Nachricht::Update { lauf, meldung } => {
                if lauf == self.update_lauf {
                    self.update_meldung(meldung);
                }
            }
            Nachricht::Fortschritt { id, anteil, text } => {
                if self.m.laedt == Some(id) && self.m.modell().id == id {
                    self.m.status = MotorStatus::Download { anteil, text };
                }
            }
            Nachricht::Geladen { id, ergebnis } => {
                self.m.laedt = None;
                self.abbruch = None;
                self.installiert_lesen();
                match ergebnis {
                    Ok(()) if self.m.modell().id == id => self.motor_starten(),
                    Ok(()) => {
                        self.m.status = if self.m.bereit() {
                            MotorStatus::Bereit
                        } else {
                            MotorStatus::Fehlt
                        }
                    }
                    Err(f) if f.contains("abgebrochen") => {
                        if self.m.modell().id == id {
                            self.m.status = MotorStatus::Fehlt;
                        }
                    }
                    Err(f) => {
                        if self.m.modell().id == id {
                            self.m.status = MotorStatus::LadenFehler(f);
                        }
                    }
                }
            }
            Nachricht::Stufe { lauf, text } => {
                if lauf == self.lauf {
                    if let MotorStatus::Startet { stufe, .. } = &mut self.m.status {
                        *stufe = text;
                    }
                }
            }
            Nachricht::Gestartet { lauf, ergebnis } => {
                if lauf != self.lauf {
                    return;
                }
                self.startet_seit = None;
                match ergebnis {
                    Ok(e) => {
                        self.erkenner = Some(e);
                        self.m.status = MotorStatus::Bereit;
                        self.arbeiter_abloesen();
                    }
                    Err(f) => self.m.status = MotorStatus::StartFehler(f),
                }
            }
            Nachricht::Live { take, start, text } => {
                if take != self.take || self.aufnahme.is_none() {
                    return;
                }
                self.live.beschaeftigt = false;
                // Ein Live-Ergebnis von einem überholten Start (der Abschnitt
                // wurde inzwischen festgeschrieben) wird verworfen.
                if start != self.live.start {
                    return;
                }
                self.live.frisch = text;
                self.m.transkript = text::verbinden(&self.live.fest, &self.live.frisch);
            }
            Nachricht::Abschnitt {
                take,
                start,
                ende,
                ergebnis,
            } => {
                if take != self.take || self.aufnahme.is_none() {
                    return;
                }
                self.live.beschaeftigt = false;
                if start != self.live.start {
                    return; // veraltet
                }
                match ergebnis {
                    Ok(text) => {
                        self.live.fest = text::verbinden(&self.live.fest, &text);
                        self.live.start = ende;
                        self.live.frisch.clear();
                        // Der Rest wird im nächsten Takt sofort neu erkannt.
                        self.live.letzte = None;
                        self.m.transkript = self.live.fest.clone();
                    }
                    Err(f) => {
                        // Nicht festschreiben: beim Beenden wird dieser
                        // Abschnitt mit erkannt (nie Text verlieren).
                        protokoll!("abschnitt: Fehler, bleibt offen: {f}");
                        self.live.fehler = true;
                    }
                }
            }
            Nachricht::Erkannt {
                take,
                ergebnis,
                sekunden,
                ms,
                ptt,
                spark,
            } => {
                protokoll!(
                    "erkannt: {:.1} s Audio in {:.0} ms ({})",
                    sekunden,
                    ms,
                    if take == self.take {
                        "aktuell"
                    } else {
                        "veraltet"
                    }
                );
                if take != self.take {
                    return;
                }
                self.m.erkennt = false;
                self.ptt_take = false;
                match ergebnis {
                    Ok(t) => {
                        let ganz = text::verbinden(&self.live.fest, &t);
                        if ganz.trim().is_empty() {
                            if !ptt {
                                self.hinweis("Nichts erkannt");
                            }
                        } else {
                            let faktor = sekunden * 1000.0 / ms.max(1.0);
                            self.m.statistik = Some(Statistik {
                                audio_s: sekunden,
                                dekodier_ms: ms,
                                faktor,
                            });
                            self.m.transkript = ganz.clone();
                            let jetzt = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs_f64())
                                .unwrap_or(0.0);
                            let id = speicher::neue_id();
                            self.m.verlauf.hinzufuegen(Eintrag {
                                id: id.clone(),
                                text: ganz.clone(),
                                seconds: sekunden,
                                factor: faktor,
                                date: jetzt - APPLE_EPOCHE,
                                spark,
                            });
                            self.m.aktueller_eintrag = Some(id);
                            speicher::verlauf_sichern(&self.m.verlauf);
                            if ptt {
                                self.zustellen(ganz);
                            }
                        }
                    }
                    Err(f) => {
                        // Der festgeschriebene Teil bleibt erhalten.
                        if self.live.fest.trim().is_empty() {
                            self.problem(f, None);
                        } else {
                            self.m.transkript = self.live.fest.clone();
                            self.problem(f, None);
                        }
                    }
                }
            }
            Nachricht::Zugestellt(z) => match z {
                Zustellung::Eingefuegt | Zustellung::Getippt => {}
                Zustellung::Zwischenablage => {
                    self.hinweis("In der Zwischenablage — zum Einfügen Strg+V")
                }
                Zustellung::Fehler(f) => self.problem(f, Some(ProblemAktion::Bedienungshilfen)),
            },
            Nachricht::Datei(ergebnis) => {
                self.m.erkennt = false;
                match ergebnis {
                    Ok((t, sekunden, ms)) if !t.is_empty() => {
                        self.m.statistik = Some(Statistik {
                            audio_s: sekunden,
                            dekodier_ms: ms,
                            faktor: sekunden * 1000.0 / ms.max(1.0),
                        });
                        self.m.transkript = t;
                        self.m.sekunden = sekunden;
                        self.m.aktueller_eintrag = None;
                    }
                    Ok(_) => self.hinweis("In der Datei wurde nichts erkannt"),
                    Err(f) => self.problem(f, None),
                }
            }
            Nachricht::GespraechAbschnitt {
                lauf,
                spur_id,
                sprecher_id,
                start_ms,
                ende_ms,
                ergebnis,
            } => {
                if lauf != self.gespraech_lauf {
                    return; // veraltet
                }
                let mut sichern = false;
                match &mut self.m.gespraech {
                    GespraechZustand::Laeuft(l) => {
                        l.offen
                            .retain(|o| !(o.sprecher_id == spur_id && o.start_ms == start_ms));
                        match ergebnis {
                            Ok(text) => abschnitt_hinzufuegen(
                                &mut l.gespraech,
                                sprecher_id,
                                start_ms,
                                ende_ms,
                                &text,
                            ),
                            Err(f) => protokoll!("gespraech: Abschnitt fehlgeschlagen: {f}"),
                        }
                    }
                    GespraechZustand::Angesehen(g) => match ergebnis {
                        Ok(text) => {
                            abschnitt_hinzufuegen(g, sprecher_id, start_ms, ende_ms, &text);
                            sichern = true;
                        }
                        Err(f) => protokoll!("gespraech: Abschnitt fehlgeschlagen: {f}"),
                    },
                    GespraechZustand::Start => {}
                }
                if sichern {
                    self.gespraech_sichern();
                }
            }
            Nachricht::MithoerenAbschnitt {
                mitschrift,
                start_ms,
                ende_ms,
                ergebnis,
            } => {
                let text = match ergebnis {
                    Ok(t) => t,
                    Err(f) => {
                        protokoll!("mithoeren: Abschnitt fehlgeschlagen: {f}");
                        String::new()
                    }
                };
                let h = &mut self.m.mithoeren;
                if h.mitschrift.id == mitschrift {
                    h.offen.retain(|o| o.0 != start_ms);
                    h.mitschrift.hinzufuegen(start_ms, ende_ms, &text);
                    // Läuft es noch, sichert der Takt; sonst gleich.
                    if !h.laeuft {
                        self.mitschrift_sichern();
                    }
                } else if let Some(ms) = self.m.mitschriften.iter_mut().find(|x| x.id == mitschrift)
                {
                    // Nachzügler einer Mitschrift, die nicht mehr gezeigt wird.
                    ms.hinzufuegen(start_ms, ende_ms, &text);
                    let ms = ms.clone();
                    if let Err(f) = mitschriften::speichern(&ms) {
                        protokoll!("mithoeren: sichern fehlgeschlagen: {f}");
                    }
                }
            }
            Nachricht::Programme { lauf, liste } => {
                if lauf == self.programme_lauf {
                    self.m.programme = liste;
                }
            }
        }
    }

    fn zustellen(&mut self, text: String) {
        let art = self.m.einstellungen.einfuegen;
        let enter = self.m.einstellungen.enter_danach;
        let ziel = self.m.einstellungen.ziel_app.clone();
        let zurueck = self.m.einstellungen.fokus_zurueck;
        if !system::freigabe() && self.m.plattform == Plattform::Mac {
            system::kopieren(&text);
            self.problem(
                "macOS hat Tonfeder die Bedienungshilfen nicht erlaubt — der Text liegt in der Zwischenablage.",
                Some(ProblemAktion::Bedienungshilfen),
            );
            return;
        }
        let tx = self.tx.clone();
        let wecken = self.wecker();
        std::thread::Builder::new()
            .name("einfuegen".into())
            .spawn(move || {
                let z = system::zustellen(&text, art, enter, ziel.as_deref(), zurueck);
                let _ = tx.send(Nachricht::Zugestellt(z));
                wecken();
            })
            .ok();
    }

    fn datei_transkribieren(&mut self, pfad: std::path::PathBuf) {
        let Some(e) = self.erkenner.clone() else {
            self.hinweis("Das Modell ist noch nicht bereit.");
            return;
        };
        if self.m.beschaeftigt() {
            return;
        }
        self.take += 1;
        self.m.erkennt = true;
        self.m.transkript.clear();
        let tx = self.tx.clone();
        let wecken = self.wecker();
        std::thread::Builder::new()
            .name("datei".into())
            .spawn(move || {
                let ergebnis = tonfeder_kern::dateien::decode_audio_file(&pfad)
                    .map_err(|f| format!("{f:#}"))
                    .and_then(|d| {
                        let t = Instant::now();
                        let text = e.erkennen(&d.samples).map_err(|f| f.to_string())?;
                        Ok((
                            text,
                            d.samples.len() as f64 / TARGET_RATE as f64,
                            t.elapsed().as_secs_f64() * 1000.0,
                        ))
                    });
                let _ = tx.send(Nachricht::Datei(ergebnis));
                wecken();
            })
            .ok();
    }

    // MARK: Erkennungsfäden

    fn arbeiter_merken(&mut self, faden: std::io::Result<std::thread::JoinHandle<()>>) {
        self.arbeiter.retain(|a| !a.is_finished());
        match faden {
            Ok(a) => self.arbeiter.push(a),
            Err(f) => protokoll!("erkennen: Faden startet nicht: {f}"),
        }
    }

    /// Das Modell geht: untätige Erkennungsfäden enden (nach dem Rest ihrer
    /// Warteschlange) und geben es frei. Der nächste Start nimmt das neue.
    fn arbeiter_freigeben(&mut self) {
        if self.mitschnitt.is_none() {
            self.gespraech_tx = None;
        }
        if self.mithoer.is_none() {
            self.mithoer_tx = None;
        }
    }

    /// Ein neues Modell ist da: auch ein laufender Mitschnitt nimmt es ab jetzt.
    fn arbeiter_abloesen(&mut self) {
        self.gespraech_tx = None;
        self.mithoer_tx = None;
        if self.mitschnitt.is_some() {
            self.gespraech_arbeiter_starten();
        }
        if self.mithoer.is_some() {
            self.mithoer_arbeiter_starten();
        }
    }

    /// Vor dem Ende der App: laufendes Gespräch und Mithören anhalten, die
    /// Reste noch erkennen und sichern — höchstens [`ABSCHLUSS_FRIST`] lang.
    pub fn abschliessen(&mut self) {
        self.mithoeren_pausieren();
        self.gespraech_beenden();
        // Ohne Sender enden die Fäden, sobald ihre Warteschlange leer ist.
        self.gespraech_tx = None;
        self.mithoer_tx = None;
        let faeden = std::mem::take(&mut self.arbeiter);
        if !abwarten(&faeden, ABSCHLUSS_FRIST) {
            protokoll!("ende: Erkennung nicht rechtzeitig fertig");
        }
        while let Ok(n) = self.rx.try_recv() {
            // Nur noch Text einsammeln, nichts Neues anstoßen.
            if matches!(
                n,
                Nachricht::GespraechAbschnitt { .. } | Nachricht::MithoerenAbschnitt { .. }
            ) {
                self.nachricht(n);
            }
        }
    }

    // MARK: Mithören

    fn mitschriften_lesen(&mut self) {
        self.m.mitschriften = mitschriften::auflisten();
    }

    /// Liest die Programme im Hintergrund (unter Linux ein PipeWire-Rundgang).
    fn programme_lesen(&mut self) {
        self.programme_lauf += 1;
        let lauf = self.programme_lauf;
        let tx = self.tx.clone();
        let wecken = self.wecker();
        std::thread::Builder::new()
            .name("programme".into())
            .spawn(move || {
                let liste = system::programme();
                let _ = tx.send(Nachricht::Programme { lauf, liste });
                wecken();
            })
            .ok();
    }

    /// Der Erkennungsfaden fürs Mithören: eine Warteschlange, derselbe Erkenner.
    fn mithoer_arbeiter_starten(&mut self) {
        if self.mithoer_tx.is_some() {
            return;
        }
        let Some(e) = self.erkenner.clone() else {
            return;
        };
        let (tx, rx) = channel::<(String, Segment)>();
        self.mithoer_tx = Some(tx);
        let antwort = self.tx.clone();
        let wecken = self.wecker();
        let faden = std::thread::Builder::new()
            .name("mithoeren-erkennen".into())
            .spawn(move || {
                while let Ok((mitschrift, segment)) = rx.recv() {
                    let t = Instant::now();
                    let ergebnis = e.erkennen(&segment.proben).map_err(|f| f.to_string());
                    // Nur Zahlen ins Protokoll — nie erkannter Text.
                    protokoll!(
                        "mithoeren: {:.1} s in {} ms",
                        segment.ende_ms.saturating_sub(segment.start_ms) as f64 / 1000.0,
                        t.elapsed().as_millis()
                    );
                    let _ = antwort.send(Nachricht::MithoerenAbschnitt {
                        mitschrift,
                        start_ms: segment.start_ms,
                        ende_ms: segment.ende_ms,
                        ergebnis,
                    });
                    wecken();
                }
            });
        self.arbeiter_merken(faden);
    }

    fn mithoeren_umschalten(&mut self) {
        if self.mithoer.is_some() {
            self.mithoeren_pausieren();
        } else {
            self.mithoeren_starten();
        }
    }

    /// Startet das Zuhören und schreibt in die gezeigte Mitschrift weiter
    /// (bzw. in eine neue). Kein Hinweisklang: der ginge beim Ausgang mit in
    /// die Mitschrift.
    fn mithoeren_starten(&mut self) {
        if !self.m.mithoeren_startbar() || self.aufnahme.is_some() || self.mitschnitt.is_some() {
            if !self.m.bereit() {
                self.hinweis("Das Modell ist noch nicht bereit.");
            }
            return;
        }
        let quelle = self.m.einstellungen.mithoeren_quelle.clone();
        match Mitschnitt::einzeln(&einzelquelle(&quelle)) {
            Ok(mi) => {
                self.mithoer_arbeiter_starten();
                let h = &mut self.m.mithoeren;
                if h.mitschrift.id.is_empty() {
                    let jetzt = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    h.mitschrift = Mitschrift::neu(
                        speicher::neue_id(),
                        jetzt,
                        mithoeren::titel_fuer(jetzt, crate::zeit::ortsversatz()),
                    );
                }
                h.mitschrift.quelle = quelle.titel();
                h.laeuft = true;
                h.titel_bearbeiten = false;
                self.mithoer_versatz = h.mitschrift.dauer;
                self.mithoer = Some(mi);
                self.letzte_mithoer_sicherung = Instant::now();
                self.welle_zuletzt = None;
                self.welle_glatt = 0.0;
                self.m.pegel.clear();
                self.m.problem = None;
                self.m.offen = Offen::Nichts;
                protokoll!("mithoeren: Start ({})", quelle.art_titel());
            }
            Err(f) => {
                let aktion =
                    (!quelle.ist_systemton()).then_some(ProblemAktion::MikrofonEinstellungen);
                self.problem(f.to_string(), aktion);
            }
        }
    }

    /// Hält an; die Reste werden noch erkannt und an die Mitschrift gehängt.
    fn mithoeren_pausieren(&mut self) {
        let Some(mi) = self.mithoer.take() else {
            return;
        };
        let dauer = self.mithoer_versatz + mi.dauer_ms();
        let reste = mi.beenden();
        self.mithoeren_einreihen(reste);
        let h = &mut self.m.mithoeren;
        h.laeuft = false;
        h.mitschrift.dauer = dauer;
        self.mitschrift_sichern();
        protokoll!("mithoeren: Pause nach {} s", dauer / 1000);
    }

    /// Gibt Abschnitte (Zeiten ab Laufbeginn) in die Erkennung und merkt sie
    /// als offen vor.
    fn mithoeren_einreihen(&mut self, segmente: Vec<Segment>) {
        let id = self.m.mithoeren.mitschrift.id.clone();
        for mut s in segmente {
            s.start_ms += self.mithoer_versatz;
            s.ende_ms += self.mithoer_versatz;
            self.m.mithoeren.offen.push((s.start_ms, s.ende_ms));
            if let Some(tx) = &self.mithoer_tx {
                let _ = tx.send((id.clone(), s));
            }
        }
    }

    /// Jedes Bild: Abschnitte schneiden, Pegel, Uhr; alle 10 s sichern.
    fn mithoeren_takt(&mut self) {
        let Some(mi) = self.mithoer.as_mut() else {
            return;
        };
        let segmente = mi.takt();
        let fehler = mi.quelle_fehler();
        let pegel = mi.pegel();
        let dauer = self.mithoer_versatz + mi.dauer_ms();
        self.mithoeren_einreihen(segmente);
        self.m.mithoeren.mitschrift.dauer = dauer;
        if let Some(f) = fehler {
            let systemton = self.m.einstellungen.mithoeren_quelle.ist_systemton();
            self.mithoeren_pausieren();
            self.problem(
                f,
                (!systemton).then_some(ProblemAktion::MikrofonEinstellungen),
            );
            return;
        }
        // Welle wie beim Diktat: im Takt des Audios, schnell hoch, langsam runter.
        let schritt = Duration::from_millis(43);
        let jetzt = Instant::now();
        let faellig_seit = self.welle_zuletzt.get_or_insert(jetzt);
        if jetzt.duration_since(*faellig_seit) >= schritt {
            *faellig_seit += schritt;
            if jetzt.duration_since(*faellig_seit) > schritt * 4 {
                *faellig_seit = jetzt;
            }
            let alt = self.welle_glatt;
            self.welle_glatt = if pegel > alt {
                alt + (pegel - alt) * 0.45
            } else {
                alt + (pegel - alt) * 0.16
            };
            self.m.pegel_schieben(self.welle_glatt);
        }
        if self.letzte_mithoer_sicherung.elapsed() >= Duration::from_secs(10) {
            self.letzte_mithoer_sicherung = Instant::now();
            self.mitschrift_sichern();
        }
    }

    /// Sichert die gezeigte Mitschrift, sobald sie Text hat, und führt die
    /// Liste nach.
    fn mitschrift_sichern(&mut self) {
        let ms = &self.m.mithoeren.mitschrift;
        if ms.id.is_empty() || ms.ist_leer() {
            return;
        }
        if let Err(f) = mitschriften::speichern(ms) {
            protokoll!("mithoeren: sichern fehlgeschlagen: {f}");
            return;
        }
        let ms = ms.clone();
        let liste = &mut self.m.mitschriften;
        match liste.iter_mut().find(|x| x.id == ms.id) {
            Some(x) => *x = ms,
            None => {
                liste.push(ms);
                liste.sort_by_key(|m| std::cmp::Reverse(m.beginn));
            }
        }
    }

    /// Zeigt eine leere Mitschrift (nur wenn gerade nicht zugehört wird).
    fn mitschrift_leeren(&mut self) {
        if self.mithoer.is_none() {
            self.m.mithoeren = Default::default();
            self.m.pegel.clear();
        }
    }

    // MARK: Gespräche

    fn gespraeche_lesen(&mut self) {
        self.m.gespraeche = gespraeche::auflisten();
    }

    /// Startet den einen Erkennungs-Arbeitsthread für Gespräche (eine
    /// Warteschlange, ein Thread); der Erkenner ist derselbe wie beim Diktat.
    fn gespraech_arbeiter_starten(&mut self) {
        if self.gespraech_tx.is_some() {
            return;
        }
        let Some(e) = self.erkenner.clone() else {
            return;
        };
        let (tx, rx) = channel::<(u64, Segment)>();
        self.gespraech_tx = Some(tx);
        let antwort = self.tx.clone();
        let wecken = self.wecker();
        let faden = std::thread::Builder::new()
            .name("gespraech-erkennen".into())
            .spawn(move || {
                // Sprechertrennung auf der Systemton-Spur: je Gespräch (Lauf)
                // eine frische Zuordnung; das Modell kommt, sobald es geladen ist.
                let mut stimmerkennung: Option<Stimmerkennung> = None;
                let mut stimmen = (0u64, gespraech::Stimmen::default());
                while let Ok((lauf, segment)) = rx.recv() {
                    let t = std::time::Instant::now();
                    let ergebnis = e.erkennen(&segment.proben).map_err(|f| f.to_string());
                    let ms = t.elapsed().as_millis();
                    // Nur Zahlen ins Protokoll — nie erkannter Text.
                    let laenge_s = segment.ende_ms.saturating_sub(segment.start_ms) as f64 / 1000.0;
                    let spur_id = segment.spur.sprecher_id().to_string();
                    let mut sprecher_id = spur_id.clone();
                    if segment.spur == Spur::System {
                        if stimmerkennung.is_none() {
                            stimmerkennung = tonfeder_kern::stimmen::datei()
                                .and_then(|d| Stimmerkennung::laden(&d));
                        }
                        if let Some(se) = &stimmerkennung {
                            if stimmen.0 != lauf {
                                stimmen = (lauf, gespraech::Stimmen::default());
                            }
                            let sig = se.signatur(&segment.proben);
                            let n = stimmen.1.zuordnen(sig.as_deref(), laenge_s as f32);
                            sprecher_id = gespraech::person_id(n);
                        }
                    }
                    let leer = match &ergebnis {
                        Ok(t) if t.trim().is_empty() => ", leer",
                        Ok(_) => "",
                        Err(_) => ", Fehler",
                    };
                    protokoll!("gespraech: {sprecher_id} {laenge_s:.1} s in {ms} ms{leer}");
                    let _ = antwort.send(Nachricht::GespraechAbschnitt {
                        lauf,
                        spur_id,
                        sprecher_id,
                        start_ms: segment.start_ms,
                        ende_ms: segment.ende_ms,
                        ergebnis,
                    });
                    wecken();
                }
            });
        self.arbeiter_merken(faden);
    }

    fn gespraech_starten(&mut self, mikrofon_ich: bool) {
        if !self.m.bereit() {
            self.hinweis("Das Modell ist noch nicht bereit.");
            return;
        }
        if self.mitschnitt.is_some() {
            return;
        }
        if self.mithoer.is_some() {
            self.hinweis("Gerade läuft Mithören – erst pausieren.");
            return;
        }
        // Ohne Mikrofon und ohne Systemton gibt es nichts mitzuschreiben.
        if !mikrofon_ich && system::systemton_hinweis().is_some() {
            self.hinweis("Auf dem Mac läuft der Mitschnitt nur mit dem Mikrofon.");
            return;
        }
        let mikro = self.m.gespraech_mikrofon().map(str::to_string);
        match Mitschnitt::starten(mikro.as_deref(), mikrofon_ich, true) {
            Ok(mi) => {
                // Das Stimmenmodell (28 MB) beim ersten Gespräch nachladen.
                tonfeder_kern::stimmen::laden_falls_noetig(|| {});
                self.gespraech_lauf += 1;
                self.gespraech_arbeiter_starten();
                let jetzt = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let g = Gespraech {
                    id: speicher::neue_id(),
                    titel: "Gespräch".into(),
                    beginn: jetzt,
                    dauer: 0,
                    quelle: "Alles".into(),
                    abschnitte: Vec::new(),
                    sprecher: gespraech::standard_sprecher(),
                    ..Default::default()
                };
                self.m.gespraech = GespraechZustand::Laeuft(GespraechLauf {
                    gespraech: g,
                    systemton: mi.systemton_laeuft(),
                    systemton_hinweis: mi.system_hinweis().map(str::to_string),
                    offen: Vec::new(),
                    systemton_hoerbar: false,
                });
                self.mitschnitt = Some(mi);
                self.letzte_gespraech_sicherung = Instant::now();
                self.m.offen = Offen::Nichts;
            }
            Err(f) => {
                self.problem(f.to_string(), Some(ProblemAktion::MikrofonEinstellungen));
            }
        }
    }

    fn gespraech_beenden(&mut self) {
        let Some(mi) = self.mitschnitt.take() else {
            return;
        };
        let dauer = mi.dauer_ms();
        // Eine Zeile mit Zahlen, die sagt, ob der Systemton mitlief und
        // ankam — die erste Frage, wenn nur „Ich“ im Gespräch steht.
        let systemton_lief = mi.systemton_laeuft();
        let systemton_spitze = mi.systemton_spitze_db();
        let hinweis = mi.system_hinweis().unwrap_or("").to_string();
        if let GespraechZustand::Laeuft(l) = &self.m.gespraech {
            let ich = l.gespraech.abschnitte_von(gespraech::ICH);
            let andere = l.gespraech.abschnitte.len() - ich;
            protokoll!(
                "gespraech: Ende nach {} s — ich {ich}, andere {andere} Abschnitte; Systemton {}, Spitze {systemton_spitze:.0} dB{}",
                dauer / 1000,
                if systemton_lief { "lief" } else { "aus" },
                if hinweis.is_empty() { String::new() } else { format!(" ({hinweis})") }
            );
        }
        let segmente = mi.beenden();
        let lauf = self.gespraech_lauf;
        // Die letzten offenen Reste noch erkennen lassen (laufend nummeriert).
        for s in segmente {
            if let Some(tx) = &self.gespraech_tx {
                let _ = tx.send((lauf, s));
            }
        }
        let zustand = std::mem::replace(&mut self.m.gespraech, GespraechZustand::Start);
        if let GespraechZustand::Laeuft(l) = zustand {
            let mut g = l.gespraech;
            g.dauer = dauer;
            self.gespraech_sichern_einzel(&g);
            self.m.gespraech = GespraechZustand::Angesehen(g);
            self.m.gespraech_titel_bearbeiten = false;
            self.gespraeche_lesen();
        }
    }

    /// Jedes Bild: holt neue Proben, schneidet Abschnitte und gibt sie in die
    /// Erkennungs-Warteschlange; behandelt Mikrofon-Fehler wie beim Diktat.
    fn gespraech_takt(&mut self) {
        let fehler = self.mitschnitt.as_ref().and_then(|m| m.mikro_fehler());
        if let Some(f) = fehler {
            self.gespraech_beenden();
            self.problem(f, Some(ProblemAktion::MikrofonEinstellungen));
            return;
        }
        if let Some(ersatz) = self.mitschnitt.as_ref().and_then(|m| m.mikro_ersatz()) {
            let gewaehlt = self.m.einstellungen.mikrofon.clone().unwrap_or_default();
            self.hinweis(&format!(
                "{gewaehlt} ist gerade nicht da, aufgenommen wird mit {ersatz}"
            ));
        }
        let Some(mi) = self.mitschnitt.as_mut() else {
            return;
        };
        let systemton = mi.systemton_laeuft();
        let systemton_hoerbar = mi.systemton_hoerbar();
        let system_hinweis = mi.system_hinweis().map(str::to_string);
        let segmente = mi.takt();
        let dauer = mi.dauer_ms();
        let lauf = self.gespraech_lauf;
        for s in segmente {
            let sprecher_id = s.spur.sprecher_id().to_string();
            let start_ms = s.start_ms;
            let ende_ms = s.ende_ms;
            if let Some(tx) = &self.gespraech_tx {
                let _ = tx.send((lauf, s));
            }
            if let GespraechZustand::Laeuft(l) = &mut self.m.gespraech {
                l.offen.push(OffenerAbschnitt {
                    sprecher_id,
                    start_ms,
                    ende_ms,
                });
            }
        }
        if let GespraechZustand::Laeuft(l) = &mut self.m.gespraech {
            l.systemton = systemton;
            l.systemton_hoerbar = systemton_hoerbar;
            if system_hinweis.is_some() && l.systemton_hinweis.is_none() {
                l.systemton_hinweis = system_hinweis;
            }
            l.gespraech.dauer = dauer;
        }
        if self.letzte_gespraech_sicherung.elapsed() >= Duration::from_secs(10) {
            self.letzte_gespraech_sicherung = Instant::now();
            self.gespraech_sichern();
        }
    }

    fn gespraech_sichern(&mut self) {
        let g = match &self.m.gespraech {
            GespraechZustand::Laeuft(l) => l.gespraech.clone(),
            GespraechZustand::Angesehen(g) => g.clone(),
            GespraechZustand::Start => return,
        };
        self.gespraech_sichern_einzel(&g);
    }

    fn gespraech_sichern_einzel(&self, g: &Gespraech) {
        if let Err(f) = gespraeche::speichern(g) {
            protokoll!("gespraech: nicht gesichert: {f}");
        }
    }

    /// Das gerade gezeigte Gespräch (laufend oder angesehen).
    fn gespraech_aktuell(&self) -> Option<&Gespraech> {
        match &self.m.gespraech {
            GespraechZustand::Laeuft(l) => Some(&l.gespraech),
            GespraechZustand::Angesehen(g) => Some(g),
            GespraechZustand::Start => None,
        }
    }

    fn gespraech_als_text(&self) -> Option<String> {
        let g = self.gespraech_aktuell()?;
        let mut aus = format!("{}\n\n", g.titel);
        for a in &g.abschnitte {
            let name = g.sprecher_name(&a.sprecher_id);
            aus.push_str(&format!("{} ({}): {}\n", name, mm_ss(a.start_ms), a.text));
        }
        Some(aus)
    }

    fn gespraech_als_markdown(&self) -> Option<(String, String)> {
        let g = self.gespraech_aktuell()?;
        let mut aus = format!("# {}\n\n", g.titel);
        for a in &g.abschnitte {
            let name = g.sprecher_name(&a.sprecher_id);
            aus.push_str(&format!(
                "**{}** · {}: {}\n\n",
                name,
                mm_ss(a.start_ms),
                a.text
            ));
        }
        Some((aus, format!("{}.md", g.titel)))
    }

    // MARK: MCP

    /// Startet oder stoppt den MCP-Server nach den Einstellungen. Fehlt das
    /// Token, wird es erzeugt und gesichert.
    fn mcp_anwenden(&mut self) {
        // Erst den alten Server freigeben, damit der Port frei wird.
        self.mcp = None;
        if !self.m.einstellungen.mcp_an {
            self.m.mcp = McpStatus::Aus;
            return;
        }
        if self.m.einstellungen.mcp_token.is_empty() {
            self.m.einstellungen.mcp_token = tonfeder_kern::mcp::neues_token();
            self.sichern();
        }
        let port = tonfeder_domain::mcp::PORT;
        match tonfeder_kern::mcp::starten(port, &self.m.einstellungen.mcp_token) {
            Ok(s) => {
                self.m.mcp = McpStatus::Laeuft {
                    adresse: tonfeder_domain::mcp::adresse(s.port()),
                };
                self.mcp = Some(s);
            }
            Err(f) => {
                protokoll!("mcp: {f}");
                self.m.mcp = McpStatus::Fehler(f);
            }
        }
    }

    // MARK: Push-to-Talk

    fn tasten_pruefen(&mut self) {
        system::kurzbefehl_erlauben(self.m.einstellungen.linux_kurzbefehl);
        let e = &self.m.einstellungen;
        let soll = e.ptt_an;
        let taste = e.ptt_taste;
        match (&self.tasten, soll) {
            (Some((_, t)), true) if *t == taste => {}
            (_, true) => {
                self.tasten = None;
                let wecken = self.wecker();
                self.tasten =
                    Tasten::starten(taste, self.tasten_tx.clone(), wecken).map(|t| (t, taste));
            }
            (Some(_), false) => {
                self.tasten = None;
                self.ptt.zuruecksetzen();
            }
            (None, false) => {}
        }
    }

    fn ptt_befehl(&mut self, b: Befehl) {
        match b {
            Befehl::Starten => self.starten(true),
            Befehl::Beenden => {
                if self.ptt_take {
                    self.beenden();
                }
            }
            Befehl::Verwerfen(grund) => {
                if self.ptt_take && self.aufnahme.is_some() {
                    self.verwerfen(grund != PttAbbruch::Escape);
                }
            }
        }
    }

    // MARK: Aufräumen

    /// Entfernt alte WAVs und Verlaufseinträge nach den Einstellungen; nicht
    /// während einer Aufnahme. Sichert den Verlauf, wenn er sich geändert hat.
    fn aufraeumen(&mut self) {
        if self.aufnahme.is_some() {
            return;
        }
        let jetzt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let wavs = self
            .m
            .einstellungen
            .aufnahmen_behalten_tage
            .map(aufraeumen::alte_aufnahmen)
            .unwrap_or(0);
        let verlauf = self
            .m
            .einstellungen
            .verlauf_behalten_tage
            .map(|t| self.m.verlauf.veraltete_entfernen(jetzt, t))
            .unwrap_or(0);
        if verlauf > 0 {
            if let Some(id) = self.m.aktueller_eintrag.as_deref() {
                if self.m.verlauf.finden(id).is_none() {
                    self.m.aktueller_eintrag = None;
                }
            }
            speicher::verlauf_sichern(&self.m.verlauf);
        }
        let gespraeche_weg =
            gespraeche::aufbewahrung_anwenden(self.m.einstellungen.gespraeche_behalten_tage);
        if gespraeche_weg > 0 {
            self.gespraeche_lesen();
            // Ein gerade angesehenes Gespräch, das aufgeräumt wurde, nicht weiter zeigen.
            if let GespraechZustand::Angesehen(g) = &self.m.gespraech {
                if !self.m.gespraeche.iter().any(|x| x.id == g.id) {
                    self.m.gespraech = GespraechZustand::Start;
                }
            }
        }
        if wavs > 0 || verlauf > 0 || gespraeche_weg > 0 {
            protokoll!(
                "aufräumen: {wavs} Aufnahmen, {verlauf} Verlaufseinträge, {gespraeche_weg} Gespräche entfernt"
            );
        }
    }

    // MARK: Aktionen

    fn aktion(&mut self, a: Aktion, ctx: &egui::Context) {
        let t = Instant::now();
        let name = format!("{a:?}");
        self.aktion_ausfuehren(a, ctx);
        let ms = t.elapsed().as_millis();
        if ms > 30 {
            protokoll!(
                "langsam: {} ms in {}",
                ms,
                name.chars().take(60).collect::<String>()
            );
        }
    }

    fn aktion_ausfuehren(&mut self, a: Aktion, ctx: &egui::Context) {
        match a {
            Aktion::AufnahmeUmschalten => self.umschalten(false),
            Aktion::AufnahmeVerwerfen => self.verwerfen(false),
            Aktion::ModellWaehlen(id) => self.modell_waehlen(id),
            Aktion::ModellLaden => self.modell_laden(),
            Aktion::DownloadAbbrechen => {
                if let Some(a) = &self.abbruch {
                    a.abbrechen();
                }
            }
            Aktion::ModellLoeschen(id) => {
                if let Some(k) = katalog::finden(MOTOR, id) {
                    if self.m.modell().id == id {
                        return; // das aktive Modell wird nicht gelöscht
                    }
                    if let Err(f) = laden::entfernen(&pfade::modell(k.ordner)) {
                        self.problem(f.to_string(), None);
                    }
                    self.installiert_lesen();
                    self.alte_modelle_lesen();
                }
            }
            Aktion::AlteModelleEntfernen => {
                let namen: Vec<String> =
                    self.m.alte_modelle.iter().map(|(n, _)| n.clone()).collect();
                for name in namen {
                    if let Err(f) = laden::entfernen(&pfade::modelle().join(&name)) {
                        self.problem(f.to_string(), None);
                    }
                }
                self.alte_modelle_lesen();
                self.installiert_lesen();
            }
            Aktion::MotorNeuStarten => self.motor_starten(),
            Aktion::ModellNeuLaden => {
                let k = self.m.modell();
                let _ = laden::entfernen(&pfade::modell(k.ordner));
                self.installiert_lesen();
                self.m.status = MotorStatus::Fehlt;
                self.modell_laden();
            }
            Aktion::Kopieren => {
                if system::kopieren(&self.m.transkript) {
                    self.hinweis("In die Zwischenablage kopiert");
                }
            }
            Aktion::Sichern => {
                if let Some(pfad) = rfd::FileDialog::new()
                    .set_file_name("Transkript.txt")
                    .save_file()
                {
                    match std::fs::write(&pfad, &self.m.transkript) {
                        Ok(()) => self.hinweis("Gesichert"),
                        Err(f) => self.problem(format!("Sichern fehlgeschlagen: {f}"), None),
                    }
                }
            }
            Aktion::BearbeitenUmschalten => {
                self.m.bearbeiten = !self.m.bearbeiten;
                if !self.m.bearbeiten {
                    if let Some(id) = self.m.aktueller_eintrag.clone() {
                        if self.m.verlauf.text_setzen(&id, &self.m.transkript) {
                            speicher::verlauf_sichern(&self.m.verlauf);
                        }
                    }
                }
            }
            Aktion::TranskriptGeaendert(t) => self.m.transkript = t,
            Aktion::VerlaufWaehlen(id) => {
                if let Some(e) = self.m.verlauf.finden(&id).cloned() {
                    self.m.transkript = e.text;
                    self.m.statistik = Some(Statistik {
                        audio_s: e.seconds,
                        dekodier_ms: 0.0,
                        faktor: e.factor,
                    });
                    self.m.sekunden = e.seconds;
                    self.m.aktueller_eintrag = Some(id);
                    self.m.bearbeiten = false;
                }
            }
            Aktion::VerlaufKopieren(id) => {
                if let Some(e) = self.m.verlauf.finden(&id) {
                    if system::kopieren(&e.text) {
                        self.hinweis("In die Zwischenablage kopiert");
                    }
                }
            }
            Aktion::VerlaufLoeschen(id) => {
                if self.m.verlauf.entfernen(&id) {
                    if self.m.aktueller_eintrag.as_deref() == Some(id.as_str()) {
                        self.m.aktueller_eintrag = None;
                    }
                    speicher::verlauf_sichern(&self.m.verlauf);
                }
            }
            Aktion::VerlaufLeeren => {
                self.m.verlauf.eintraege.clear();
                self.m.aktueller_eintrag = None;
                speicher::verlauf_sichern(&self.m.verlauf);
            }
            Aktion::AufnahmenZeigen => {
                let _ = std::fs::create_dir_all(pfade::aufnahmen());
                system::oeffnen(&pfade::aufnahmen());
            }
            Aktion::AufnahmenLoeschen => {
                let _ = std::fs::remove_dir_all(pfade::aufnahmen());
                self.m.aufnahmen_groesse = groesse_text(&pfade::aufnahmen());
            }
            Aktion::ModellordnerZeigen => {
                let _ = std::fs::create_dir_all(pfade::modelle());
                system::oeffnen(&pfade::modelle());
            }
            Aktion::ModellordnerWaehlen => {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Ordner für die Modelle")
                    .set_directory(pfade::modelle())
                    .pick_folder()
                {
                    self.modellordner_setzen(Some(p.display().to_string()));
                }
            }
            Aktion::ModellordnerStandard => self.modellordner_setzen(None),
            Aktion::ProtokollOeffnen => system::oeffnen(&pfade::protokoll()),
            Aktion::Oeffnen(o) => {
                if matches!(o, Offen::Einstellungen(_) | Offen::PttSchnell) {
                    self.m.laufende_apps = system::laufende_apps();
                    self.m.beim_anmelden = system::beim_anmelden();
                }
                if matches!(o, Offen::Einstellungen(_)) {
                    self.geraete_lesen();
                    self.m.aufnahmen_groesse = groesse_text(&pfade::aufnahmen());
                    self.m.ptt_freigabe = system::freigabe();
                    self.alte_modelle_lesen();
                }
                if o == Offen::Mikrofon {
                    self.geraete_lesen();
                }
                if o == Offen::MithoerenQuelle {
                    self.geraete_lesen();
                    self.programme_lesen();
                }
                self.m.offen = o;
            }
            Aktion::Schliessen => {
                // Bestätigungen kehren in die Einstellungen zurück, wenn sie von dort kamen.
                self.m.offen = Offen::Nichts;
            }
            Aktion::Sprache(s) => {
                self.m.einstellungen.sprache = s;
                self.sichern();
            }
            Aktion::Mikrofon(g) => {
                if !self.m.beschaeftigt() {
                    self.m.einstellungen.mikrofon = g;
                    self.sichern();
                }
            }
            Aktion::PttAn(an) => {
                self.m.einstellungen.ptt_an = an;
                self.sichern();
                if an && !system::freigabe() && self.m.plattform == Plattform::Mac {
                    let _ = system::freigabe_anfragen();
                }
                self.tasten_pruefen();
            }
            Aktion::PttTaste(t) => {
                self.m.einstellungen.ptt_taste = t;
                self.sichern();
                self.tasten_pruefen();
            }
            Aktion::ZielApp(z) => {
                let e = &mut self.m.einstellungen;
                match z {
                    Some((name, id)) => {
                        e.ziel_name = Some(name);
                        e.ziel_app = Some(id);
                    }
                    None => {
                        e.ziel_name = None;
                        e.ziel_app = None;
                    }
                }
                self.sichern();
            }
            Aktion::FokusZurueck(an) => {
                self.m.einstellungen.fokus_zurueck = an;
                self.sichern();
            }
            Aktion::Ton(an) => {
                self.m.einstellungen.ton = an;
                self.sichern();
            }
            Aktion::EchoFiltern(an) => {
                self.m.einstellungen.echo_filtern = an;
                self.sichern();
            }
            Aktion::EchoAusgabe(g) => {
                self.m.einstellungen.echo_ausgabe = g;
                self.sichern();
            }
            Aktion::BeimAnmelden(an) => match system::beim_anmelden_setzen(an) {
                Ok(()) => self.m.beim_anmelden = system::beim_anmelden(),
                Err(f) => self.problem(format!("Anmeldeobjekt ließ sich nicht ändern: {f}"), None),
            },
            Aktion::TasteAufnehmen(an) => {
                self.lauscher = None;
                self.m.taste_aufnehmen = false;
                if an {
                    // Während der Aufnahme darf die alte Taste nichts auslösen.
                    self.tasten = None;
                    let (tx, rx) = channel();
                    self.lauscher = system::Lauscher::starten(tx, self.wecker()).map(|l| (l, rx));
                    self.m.taste_aufnehmen = self.lauscher.is_some();
                } else {
                    self.tasten_pruefen();
                }
            }
            Aktion::EinfuegenArt(e) => {
                self.m.einstellungen.einfuegen = e;
                self.sichern();
            }
            Aktion::EnterDanach(an) => {
                self.m.einstellungen.enter_danach = an;
                self.sichern();
            }
            Aktion::AufnahmenBehalten(an) => {
                self.m.einstellungen.aufnahmen_behalten = an;
                self.sichern();
            }
            Aktion::AufnahmenBehaltenTage(t) => {
                self.m.einstellungen.aufnahmen_behalten_tage = t;
                self.sichern();
            }
            Aktion::VerlaufBehaltenTage(t) => {
                self.m.einstellungen.verlauf_behalten_tage = t;
                self.sichern();
            }
            Aktion::AnzeigeBeimDiktieren(an) => {
                self.m.einstellungen.anzeige_beim_diktieren = an;
                self.sichern();
            }
            Aktion::Thema(t) => {
                self.m.einstellungen.thema = t;
                self.sichern();
            }
            Aktion::ProblemWeg => self.m.problem = None,
            Aktion::ProblemLoesen(p) => {
                self.m.problem = None;
                match p {
                    ProblemAktion::MikrofonEinstellungen => system::mikrofon_einstellungen(),
                    ProblemAktion::Bedienungshilfen => {
                        let _ = system::freigabe_anfragen();
                    }
                    ProblemAktion::ErneutStarten => self.motor_starten(),
                    ProblemAktion::NeuLaden => self.modell_laden(),
                }
            }
            Aktion::FreigabeAnfragen => {
                if self.m.plattform == Plattform::Linux {
                    // pkexec wartet auf die Passwortabfrage — nicht im
                    // Fenster-Thread, sonst steht die Oberfläche so lange.
                    if self.freigabe_rx.is_none() {
                        let (tx, rx) = channel();
                        let wecken = self.wecker();
                        let gestartet =
                            std::thread::Builder::new()
                                .name("freigabe".into())
                                .spawn(move || {
                                    let _ = tx.send(system::freigabe_anfragen());
                                    wecken();
                                });
                        if gestartet.is_ok() {
                            self.freigabe_rx = Some(rx);
                        }
                    }
                } else {
                    let _ = system::freigabe_anfragen();
                }
            }
            Aktion::PortalNeuFragen => system::portal_neu_fragen(),
            Aktion::LinuxKurzbefehl(an) => {
                self.m.einstellungen.linux_kurzbefehl = an;
                self.sichern();
                self.tasten = None;
                self.tasten_pruefen();
            }
            Aktion::NeuStarten => {
                self.abschliessen();
                system::neu_starten()
            }
            Aktion::DateiTranskribieren(p) => self.datei_transkribieren(p),
            Aktion::DateiWaehlen => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Audio", &["wav", "flac", "mp3", "m4a", "ogg", "aac"])
                    .pick_file()
                {
                    self.datei_transkribieren(p);
                }
            }
            Aktion::TestEinfuegen => {
                self.m.offen = Offen::Nichts;
                let tx = self.tx.clone();
                let wecken = self.wecker();
                let art = self.m.einstellungen.einfuegen;
                let ziel = self.m.einstellungen.ziel_app.clone();
                let zurueck = self.m.einstellungen.fokus_zurueck;
                std::thread::spawn(move || {
                    // Zeit, um in die Ziel-App zu wechseln.
                    std::thread::sleep(Duration::from_secs(3));
                    let z =
                        system::zustellen("Tonfeder Test ✓", art, false, ziel.as_deref(), zurueck);
                    let _ = tx.send(Nachricht::Zugestellt(z));
                    wecken();
                });
                self.hinweis("In 3 Sekunden — jetzt in die Ziel-App klicken");
            }
            Aktion::BereichWaehlen(b) => {
                if b != self.m.bereich {
                    self.m.bereich = b;
                    if b == Bereich::Gespraeche {
                        self.gespraeche_lesen();
                    }
                    // Beim Mithören zuletzt Gehörtes zeigen, damit man
                    // weiterschreiben kann.
                    if b == Bereich::Mithoeren
                        && self.mithoer.is_none()
                        && self.m.mithoeren.mitschrift.id.is_empty()
                    {
                        if let Some(ms) = self.m.mitschriften.first() {
                            self.m.mithoeren.mitschrift = ms.clone();
                        }
                    }
                }
            }
            Aktion::MithoerenUmschalten => self.mithoeren_umschalten(),
            Aktion::MithoerenQuelle(q) => {
                if self.mithoer.is_none() {
                    self.m.einstellungen.mithoeren_quelle = q;
                    self.sichern();
                }
            }
            Aktion::ProgrammeAktualisieren => self.programme_lesen(),
            Aktion::MitschriftNeu => self.mitschrift_leeren(),
            Aktion::MitschriftOeffnen(id) => {
                if self.mithoer.is_none() {
                    if let Some(ms) = self.m.mitschriften.iter().find(|x| x.id == id) {
                        self.m.mithoeren = crate::modell::Mithoeren {
                            mitschrift: ms.clone(),
                            ..Default::default()
                        };
                        self.m.pegel.clear();
                    }
                }
            }
            Aktion::MitschriftTitel(t) => {
                self.m.mithoeren.mitschrift.titel = t;
                self.mitschrift_sichern();
            }
            Aktion::MitschriftTitelBearbeiten(an) => {
                self.m.mithoeren.titel_bearbeiten = an;
                if !an {
                    // Ein leerer Titel bekommt wieder den aus dem Datum.
                    let ms = &mut self.m.mithoeren.mitschrift;
                    if ms.titel.trim().is_empty() {
                        ms.titel = mithoeren::titel_fuer(ms.beginn, crate::zeit::ortsversatz());
                    }
                    self.mitschrift_sichern();
                }
            }
            Aktion::MitschriftKopieren => {
                let text = self.m.mithoeren.mitschrift.als_text();
                if !text.is_empty() && system::kopieren(&text) {
                    self.hinweis("In die Zwischenablage kopiert");
                }
            }
            Aktion::MitschriftAlsMarkdown => {
                let ms = &self.m.mithoeren.mitschrift;
                let (text, name) = (ms.als_markdown(), ms.dateiname());
                if let Some(pfad) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                    match std::fs::write(&pfad, &text) {
                        Ok(()) => self.hinweis("Gesichert"),
                        Err(f) => self.problem(format!("Sichern fehlgeschlagen: {f}"), None),
                    }
                }
            }
            Aktion::MitschriftLoeschen => {
                self.m.offen = Offen::Nichts;
                if self.mithoer.is_some() {
                    return;
                }
                let id = self.m.mithoeren.mitschrift.id.clone();
                if !id.is_empty() && mitschriften::loeschen(&id) {
                    self.mitschriften_lesen();
                    self.mitschrift_leeren();
                }
            }
            Aktion::GespraechNeu => {
                if self.mitschnitt.is_none() {
                    self.m.gespraech = GespraechZustand::Start;
                    self.m.gespraech_titel_bearbeiten = false;
                }
            }
            Aktion::GespraechStarten => self.gespraech_starten(self.m.gespraech_mikrofon_ich),
            Aktion::GespraechMikrofonIch(an) => self.m.gespraech_mikrofon_ich = an,
            Aktion::GespraechMikrofon(name) => {
                self.m.einstellungen.gespraech_mikrofon = name;
                self.sichern();
            }
            Aktion::GespraechBeenden => self.gespraech_beenden(),
            Aktion::GespraechOeffnen(id) => {
                if self.mitschnitt.is_some() {
                    return;
                }
                if let Some(g) = gespraeche::laden(&id) {
                    self.m.gespraech = GespraechZustand::Angesehen(g);
                    self.m.gespraech_titel_bearbeiten = false;
                }
            }
            Aktion::GespraechTitel(t) => {
                if let GespraechZustand::Angesehen(g) = &mut self.m.gespraech {
                    g.titel = t;
                }
                self.gespraech_sichern();
            }
            Aktion::GespraechTitelBearbeiten(b) => self.m.gespraech_titel_bearbeiten = b,
            Aktion::SprecherName(id, name) => {
                match &mut self.m.gespraech {
                    GespraechZustand::Laeuft(l) => l.gespraech.sprecher_umbenennen(&id, &name),
                    GespraechZustand::Angesehen(g) => g.sprecher_umbenennen(&id, &name),
                    GespraechZustand::Start => return,
                }
                self.gespraech_sichern();
            }
            Aktion::SprecherZusammenlegen(von, nach) => {
                // Nur im fertigen Gespräch: läuft es noch, ordnet die
                // Stimmerkennung neue Abschnitte wieder der alten Kennung zu.
                if let GespraechZustand::Angesehen(g) = &mut self.m.gespraech {
                    g.sprecher_zusammenlegen(&von, &nach);
                    protokoll!("gespraech: {von} in {nach} zusammengelegt");
                    self.gespraech_sichern();
                }
            }
            Aktion::GespraechKopieren => {
                if let Some(text) = self.gespraech_als_text() {
                    if system::kopieren(&text) {
                        self.hinweis("In die Zwischenablage kopiert");
                    }
                }
            }
            Aktion::GespraechAlsMarkdown => {
                if let Some((text, name)) = self.gespraech_als_markdown() {
                    if let Some(pfad) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                        match std::fs::write(&pfad, &text) {
                            Ok(()) => self.hinweis("Gesichert"),
                            Err(f) => self.problem(format!("Sichern fehlgeschlagen: {f}"), None),
                        }
                    }
                }
            }
            Aktion::GespraechLoeschen => {
                let id = match &self.m.gespraech {
                    GespraechZustand::Angesehen(g) => g.id.clone(),
                    _ => return,
                };
                if gespraeche::loeschen(&id) {
                    self.gespraeche_lesen();
                    self.m.gespraech = GespraechZustand::Start;
                }
            }
            Aktion::GespraecheZeigen => {
                let _ = std::fs::create_dir_all(pfade::gespraeche());
                system::oeffnen(&pfade::gespraeche());
            }
            Aktion::McpAn(an) => {
                self.m.einstellungen.mcp_an = an;
                self.sichern();
                self.mcp_anwenden();
            }
            Aktion::McpAdresseKopieren => {
                if let Some(adresse) = self.m.mcp.adresse() {
                    if system::kopieren(adresse) {
                        self.hinweis("Adresse kopiert");
                    }
                }
            }
            Aktion::McpBefehlKopieren => {
                let befehl = tonfeder_domain::mcp::claude_befehl(
                    tonfeder_domain::mcp::PORT,
                    &self.m.einstellungen.mcp_token,
                );
                if system::kopieren(&befehl) {
                    self.hinweis("Befehl für Claude Code kopiert");
                }
            }
            Aktion::McpTokenKopieren => {
                if system::kopieren(&self.m.einstellungen.mcp_token) {
                    self.hinweis("Token kopiert");
                }
            }
            Aktion::McpTokenNeu => {
                self.m.einstellungen.mcp_token = tonfeder_kern::mcp::neues_token();
                self.sichern();
                self.mcp_anwenden();
                self.hinweis("Neues Token — in den Clients neu eintragen");
            }
            Aktion::UpdateSuchen => self.update_suchen(),
            Aktion::UpdateEinspielen => self.update_einspielen(false),
            Aktion::UpdateAuto(an) => {
                self.m.einstellungen.auto_update = an;
                self.sichern();
            }
            Aktion::GespraecheBehaltenTage(t) => {
                self.m.einstellungen.gespraeche_behalten_tage = t;
                self.sichern();
            }
            Aktion::Fenster(b) => ctx.send_viewport_cmd(match b {
                FensterBefehl::Ziehen => egui::ViewportCommand::StartDrag,
                FensterBefehl::Minimieren => egui::ViewportCommand::Minimized(true),
                FensterBefehl::Maximieren => {
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    egui::ViewportCommand::Maximized(!max)
                }
                FensterBefehl::Schliessen => egui::ViewportCommand::Close,
            }),
        }
    }

    // MARK: Takt

    fn tastatur(&mut self, ctx: &egui::Context) {
        let schreibt = ctx.egui_wants_keyboard_input();
        let (leer, r, esc, kopieren, sichern, oeffnen) = ctx.input(|i| {
            let m = i.modifiers.command;
            (
                i.key_pressed(egui::Key::Space) && !i.modifiers.any(),
                i.key_pressed(egui::Key::R) && m,
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::C) && m && i.modifiers.shift,
                i.key_pressed(egui::Key::S) && m,
                i.key_pressed(egui::Key::O) && m,
            )
        });
        let frei = self.m.offen == Offen::Nichts && !self.m.bearbeiten && !self.m.taste_aufnehmen;
        if ((leer && frei && !schreibt) || r) && !self.m.ptt_gehalten {
            self.umschalten(false);
        }
        if esc && self.aufnahme.is_some() && !self.ptt_take {
            self.verwerfen(false);
        }
        if kopieren && !self.m.transkript.is_empty() {
            self.aktion(Aktion::Kopieren, ctx);
        }
        if sichern && !self.m.transkript.is_empty() {
            self.aktion(Aktion::Sichern, ctx);
        }
        if oeffnen {
            self.aktion(Aktion::DateiWaehlen, ctx);
        }
    }

    pub fn takt(&mut self, ctx: &egui::Context) {
        let t_takt = Instant::now();
        self.takt_innen(ctx);
        let ms = t_takt.elapsed().as_millis();
        if ms > 30 {
            protokoll!("langsam: {ms} ms im Takt");
        }
        self.probe(ctx);
    }

    /// Entwicklerhilfe: `TONFEDER_PROBE=1` spielt Aufnahme → Verlauf löschen →
    /// Stopp nach und protokolliert langsame Schritte.
    fn probe(&mut self, ctx: &egui::Context) {
        if std::env::var_os("TONFEDER_PROBE").is_none()
            || !self.m.bereit() && self.probe_schritt == 0
        {
            return;
        }
        let t = self.m.zeit;
        let schritte: [(f64, &str); 4] = [
            (2.0, "start"),
            (3.5, "loeschen"),
            (4.0, "loeschen"),
            (6.0, "stopp"),
        ];
        if let Some((zeit, was)) = schritte.get(self.probe_schritt) {
            if t >= *zeit {
                self.probe_schritt += 1;
                protokoll!("probe: {was}");
                match *was {
                    "start" => self.aktion(Aktion::AufnahmeUmschalten, ctx),
                    "loeschen" => {
                        if let Some(id) = self.m.verlauf.eintraege.last().map(|e| e.id.clone()) {
                            self.aktion(Aktion::VerlaufLoeschen(id), ctx);
                        }
                    }
                    _ => self.aktion(Aktion::AufnahmeUmschalten, ctx),
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn takt_innen(&mut self, ctx: &egui::Context) {
        self.m.zeit = self.start.elapsed().as_secs_f64();
        while let Ok(n) = self.rx.try_recv() {
            self.nachricht(n);
        }
        self.update_takt(ctx);
        while let Ok(e) = self.tasten_rx.try_recv() {
            if !self.tasten_gesehen {
                self.tasten_gesehen = true;
                protokoll!("ptt: Oberfläche erhält Tastenereignisse");
            }
            if let Some(b) = self.ptt.verarbeiten(e) {
                // Nur der Befehl (Start/Ende/Abbruch), nie andere Tasten.
                protokoll!("ptt: {b:?} (Modell bereit: {})", self.m.bereit());
                self.ptt_befehl(b);
            }
        }
        let gelauscht = self
            .lauscher
            .as_ref()
            .and_then(|(_, rx)| rx.try_recv().ok());
        if let Some(t) = gelauscht {
            protokoll!("ptt: Taste aufgenommen: {t:?}");
            self.lauscher = None;
            self.m.taste_aufnehmen = false;
            match t {
                // Linke und rechte Maustaste braucht man zum Klicken.
                Some(tonfeder_domain::einstellungen::Taste::Maus(b)) if b < 2 => {}
                Some(t) => {
                    self.m.einstellungen.ptt_taste = t;
                    self.sichern();
                    self.hinweis(&format!(
                        "Push-to-Talk: {}",
                        t.titel_fuer(self.m.plattform.kennung())
                    ));
                }
                None => {}
            }
            self.tasten_pruefen();
        }
        // Menüleiste: Befehle, Zustand der Aufnahme im Menü.
        let leisten_befehle = self
            .leiste
            .as_ref()
            .map(|l| l.befehle())
            .unwrap_or_default();
        for b in leisten_befehle {
            match b {
                system::LeistenBefehl::Umschalten => self.umschalten(false),
                system::LeistenBefehl::Zeigen => self.fenster_zeigen(ctx),
                system::LeistenBefehl::Beenden => {
                    self.beenden_angefordert = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if let Some(l) = &mut self.leiste {
            // Die Leiste gehört zum System: ihre Farbe folgt dessen Modus,
            // nicht dem Thema der App.
            if let Some(t) = ctx.input(|i| i.raw.system_theme) {
                l.dunkel_setzen(t == egui::Theme::Dark);
            }
            let laeuft = self.aufnahme.is_some();
            if laeuft != self.leiste_aufnahme {
                self.leiste_aufnahme = laeuft;
                l.aufnahme_anzeigen(laeuft);
            }
        }
        // Mit Menüleisten-Symbol versteckt Schließen das Fenster nur — Push-to-Talk
        // bleibt aktiv. Ohne Symbol (z. B. Desktop ohne Infobereich) wird beendet.
        if self.leiste.is_some()
            && !self.beenden_angefordert
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.versteckt = true;
            if system::fenster_versteckbar() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                // Reines Wayland: Verstecken geht dort nicht, also minimieren.
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            system::im_dock(false);
        }
        while let Ok(b) = self.befehle.try_recv() {
            if b == "toggle" {
                self.umschalten(true);
            } else if b == "zeigen" {
                self.fenster_zeigen(ctx);
            }
        }
        // Wächter: ein verlorenes Loslassen beendet die Aufnahme trotzdem.
        if self.ptt.gehalten() && self.letzter_waechter.elapsed() >= Duration::from_millis(400) {
            self.letzter_waechter = Instant::now();
            if let Some(unten) = self.tasten.as_ref().and_then(|(t, _)| t.unten()) {
                let ms = self.start.elapsed().as_millis() as u64;
                if let Some(b) = self.ptt.verarbeiten(Ereignis::Waechter { unten, ms }) {
                    self.ptt_befehl(b);
                }
            }
        }
        // Linux: Antwort der Passwortabfrage für die Gruppe „input“.
        if let Some(antwort) = self.freigabe_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.freigabe_rx = None;
            match antwort {
                Ok(()) if system::freigabe() => {}
                Ok(()) => self.m.linux_freigabe = FreigabeStand::Neuanmeldung,
                Err(f) => self.hinweis(&f),
            }
        }
        // Linux: der Portal-Dialog meldet sich sofort (das Portal weckt die
        // Oberfläche), nicht erst beim nächsten 2-s-Blick.
        let portal = system::portal_stand();
        if portal != self.m.portal {
            self.m.portal = portal;
            self.m.ptt_freigabe = system::freigabe();
        }
        if self.letzte_pruefung.elapsed() >= Duration::from_secs(2) {
            self.letzte_pruefung = Instant::now();
            let vorher = self.m.ptt_freigabe;
            self.m.ptt_freigabe = system::freigabe();
            self.m.portal = system::portal_stand();
            if self.m.ptt_freigabe && self.m.plattform == Plattform::Linux {
                self.m.linux_freigabe = FreigabeStand::Bereit;
            }
            if !vorher && self.m.ptt_freigabe {
                self.tasten = None;
                self.tasten_pruefen();
            }
        }
        if let (Some(seit), MotorStatus::Startet { seit_s, .. }) =
            (self.startet_seit, &mut self.m.status)
        {
            *seit_s = seit.elapsed().as_secs();
        }
        // Alte Aufnahmen und Verlaufseinträge stündlich aufräumen (nicht
        // während einer Aufnahme).
        if self.aufnahme.is_none() && self.letzte_aufraeumung.elapsed() >= Duration::from_secs(3600)
        {
            self.letzte_aufraeumung = Instant::now();
            self.aufraeumen();
        }
        self.aufnahme_takt();
        self.gespraech_takt();
        self.mithoeren_takt();
        let jetzt_ms = self.start.elapsed().as_millis() as u64;
        // Entwicklerhilfe: `TONFEDER_ANZEIGE=1` zeigt die Anzeige zum Prüfen.
        let erzwungen = std::env::var_os("TONFEDER_ANZEIGE").is_some();
        let hud = erzwungen
            || self.m.einstellungen.anzeige_beim_diktieren
                && self.ptt_take
                && ((self.aufnahme.is_some() && self.ptt.anzeige(jetzt_ms)) || self.m.erkennt);
        self.anzeige_takt(hud);
        // Entwicklerhilfe: `TONFEDER_DATEI=<audio>` transkribiert nach dem Start.
        if !self.datei_erledigt && self.m.bereit() {
            self.datei_erledigt = true;
            if let Ok(p) = std::env::var("TONFEDER_DATEI") {
                self.datei_transkribieren(p.into());
            }
        }
        if self.hinweis_bis.is_some_and(|t| Instant::now() >= t) {
            self.m.hinweis = None;
            self.hinweis_bis = None;
        }
        // Dateien ins Fenster ziehen.
        let (schwebt, fallen) =
            ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        self.m.ziehen = schwebt;
        if let Some(p) = fallen
            .first()
            .map(|d| d.path().to_path_buf())
            .filter(|p| !p.as_os_str().is_empty())
        {
            self.datei_transkribieren(p);
        }
        self.tastatur(ctx);
        // Thema: System folgen oder fest.
        let thema = match self.m.einstellungen.thema.as_str() {
            "system" => match ctx.input(|i| i.raw.system_theme) {
                Some(egui::Theme::Dark) => Thema::Dunkel,
                _ => Thema::Hell,
            },
            name => Thema::aus_name(name).unwrap_or(Thema::Hell),
        };
        if thema != self.thema || self.m.zeit < 0.1 {
            self.thema = thema;
            thema::anwenden(ctx, thema);
        }
        if let Some(ms) = self.m.bildtakt_ms() {
            ctx.request_repaint_after(Duration::from_millis(ms));
        } else if self.ptt.gehalten() || self.m.hinweis.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn fenster_zeigen(&mut self, ctx: &egui::Context) {
        self.versteckt = false;
        system::im_dock(true);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Die Anzeige beim Diktieren in andere Apps: nativ, wo es geht (macOS,
    /// nicht aktivierendes Panel), sonst zeichnet die Oberfläche sie selbst.
    fn anzeige_takt(&mut self, sichtbar: bool) {
        if sichtbar && self.anzeige.is_none() && !self.anzeige_versucht {
            self.anzeige_versucht = true;
            self.anzeige = system::Anzeige::neu();
        }
        let Some(a) = self.anzeige.as_mut() else {
            self.m.hud = sichtbar;
            return;
        };
        self.m.hud = false;
        if !sichtbar {
            a.verbergen();
            return;
        }
        let f = Thema::Dunkel.farben();
        let rgba = |c: egui::Color32| {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ]
        };
        let mut flaeche = rgba(f.bg_canvas);
        flaeche[3] = 0.94;
        let farben = system::AnzeigeFarben {
            flaeche,
            rand: rgba(f.border_strong),
            titel: rgba(f.text_muted),
            text: rgba(f.text_default),
            leer: rgba(f.text_faint),
            akzent: rgba(f.akzent_normal),
            warnung: rgba(f.warnung_normal),
        };
        let titel = if self.m.erkennt {
            "Wird eingefügt …"
        } else {
            "Hört zu — loslassen zum Einfügen"
        };
        let leer = self.m.transkript.is_empty();
        let text = if leer {
            "Sprich einfach los."
        } else {
            self.m.transkript.as_str()
        };
        let puls = ((self.m.zeit * std::f64::consts::PI / 0.7).sin() * 0.5 + 0.5) as f32;
        a.zeigen(titel, text, leer, self.m.erkennt, puls, &farben);
        self.ctx.request_repaint_after(Duration::from_millis(50));
    }

    /// Entwicklerhilfe: `TONFEDER_BILD=<pfad>` speichert nach dem Start ein
    /// Bildschirmfoto des Fensters (ohne die nativen Fensterknöpfe).
    pub fn bild_pruefen(&mut self, ctx: &egui::Context) {
        let Ok(pfad) = std::env::var("TONFEDER_BILD") else {
            return;
        };
        let warten: f64 = std::env::var("TONFEDER_BILD_NACH")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(3.0);
        ctx.request_repaint_after(Duration::from_millis(50));
        if self.m.zeit < warten || self.bild_angefordert {
            return;
        }
        self.bild_angefordert = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |b| {
                let roh: Vec<u8> = b.pixels.iter().flat_map(|p| p.to_array()).collect();
                let _ = image::save_buffer(
                    &pfad,
                    &roh,
                    b.width() as u32,
                    b.height() as u32,
                    image::ExtendedColorType::Rgba8,
                );
                std::process::exit(0);
            }),
        ));
    }

    pub fn zeichnen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = Instant::now();
        let aktionen = crate::ansicht::zeichnen(ui, &self.m, self.thema.farben());
        let ms = t.elapsed().as_millis();
        if ms > 30 {
            protokoll!("langsam: {ms} ms beim Zeichnen");
        }
        for a in aktionen {
            self.aktion(a, &ctx);
        }
    }
}

/// So lange darf das Beenden auf die letzten Abschnitte warten.
const ABSCHLUSS_FRIST: Duration = Duration::from_secs(10);

/// Wartet, bis alle Fäden fertig sind; `false`, wenn die Frist vorher abläuft.
fn abwarten(faeden: &[std::thread::JoinHandle<()>], frist: Duration) -> bool {
    let ende = Instant::now() + frist;
    while faeden.iter().any(|f| !f.is_finished()) {
        if Instant::now() >= ende {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Mittelt eine Pegelfolge auf `n` Werte (kleine Welle im Verlauf).
fn verdichten(werte: &[f32], n: usize) -> Vec<f32> {
    if werte.is_empty() {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let a = i * werte.len() / n;
            let b = ((i + 1) * werte.len() / n).max(a + 1).min(werte.len());
            werte[a..b].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

fn aufnahme_sichern(proben: &[f32]) {
    let ordner = pfade::aufnahmen();
    if std::fs::create_dir_all(&ordner).is_err() {
        return;
    }
    let name = format!(
        "{}.wav",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    if let Err(f) = tonfeder_kern::aufnahme::write_wav(proben, TARGET_RATE, &ordner.join(name)) {
        protokoll!("aufnahme: WAV nicht gesichert: {f}");
    }
    // Nur die letzten 50 behalten.
    if let Ok(eintraege) = std::fs::read_dir(&ordner) {
        let mut wavs: Vec<_> = eintraege
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "wav"))
            .collect();
        if wavs.len() > AUFNAHMEN_GRENZE {
            wavs.sort();
            for p in &wavs[..wavs.len() - AUFNAHMEN_GRENZE] {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn groesse_text(ordner: &std::path::Path) -> String {
    let bytes: u64 = std::fs::read_dir(ordner)
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0);
    format!("{:.1} MB", bytes as f64 / 1e6).replace('.', ",")
}

/// Hängt einen erkannten Abschnitt an ein Gespräch und hält es nach Startzeit
/// geordnet. Leerer Text wird verworfen.
fn abschnitt_hinzufuegen(
    g: &mut Gespraech,
    sprecher_id: String,
    start_ms: u64,
    ende_ms: u64,
    text: &str,
) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    g.abschnitte.push(Abschnitt {
        start_ms,
        ende_ms,
        sprecher_id: sprecher_id.clone(),
        text: text.to_string(),
    });
    g.abschnitte.sort_by_key(|a| a.start_ms);
    g.sprecher_sicherstellen(&sprecher_id);
}

/// „mm:ss“ aus Millisekunden.
fn mm_ss(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Gibt den Modellordner aus den Einstellungen an die Pfade weiter.
/// Was der Mitschnitt öffnen soll, für die gewählte Quelle.
fn einzelquelle(q: &Quelle) -> Einzelquelle {
    match q {
        Quelle::Eingang { geraet } => Einzelquelle::Mikrofon(geraet.clone()),
        Quelle::Ausgang { geraet } => {
            Einzelquelle::Systemton(SystemtonZiel::Ausgang(geraet.clone()))
        }
        Quelle::Programm(p) => Einzelquelle::Systemton(SystemtonZiel::Programm(p.kennung.clone())),
    }
}

fn modellordner_anwenden(e: &tonfeder_domain::einstellungen::Einstellungen) {
    let namen: Vec<&str> = katalog::alle(MOTOR)
        .iter()
        .map(|k| k.ordner)
        .chain([katalog::STIMMEN.ordner])
        .collect();
    pfade::modelle_setzen(
        e.modelle_ordner.as_ref().map(std::path::PathBuf::from),
        &namen,
    );
}

#[cfg(test)]
mod tests {

    #[test]
    fn jede_quelle_oeffnet_das_passende() {
        use tonfeder_domain::mithoeren::Programm;
        assert_eq!(
            einzelquelle(&Quelle::Eingang { geraet: None }),
            Einzelquelle::Mikrofon(None)
        );
        assert_eq!(
            einzelquelle(&Quelle::Ausgang {
                geraet: Some("Kopfhörer".into())
            }),
            Einzelquelle::Systemton(SystemtonZiel::Ausgang(Some("Kopfhörer".into())))
        );
        assert_eq!(
            einzelquelle(&Quelle::Programm(Programm {
                kennung: "firefox".into(),
                name: "Firefox".into()
            })),
            Einzelquelle::Systemton(SystemtonZiel::Programm("firefox".into()))
        );
    }
    use super::*;

    #[test]
    fn abwarten_laesst_die_warteschlange_leerlaufen() {
        let (tx, rx) = channel::<u32>();
        let (aus_tx, aus) = channel::<u32>();
        let faden = std::thread::spawn(move || {
            while let Ok(n) = rx.recv() {
                std::thread::sleep(Duration::from_millis(20));
                let _ = aus_tx.send(n);
            }
        });
        for n in 0..3 {
            tx.send(n).unwrap();
        }
        let faeden = [faden];
        // Solange der Sender lebt, endet der Faden nicht: die Frist greift.
        assert!(!abwarten(&faeden, Duration::from_millis(30)));
        drop(tx);
        assert!(abwarten(&faeden, Duration::from_secs(5)));
        assert_eq!(aus.try_iter().collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn verdichten_nimmt_spitzen() {
        assert_eq!(verdichten(&[], 3), vec![0.0; 3]);
        assert_eq!(verdichten(&[0.1, 0.9, 0.2, 0.3], 2), vec![0.9, 0.3]);
        assert_eq!(verdichten(&[0.5], 3).len(), 3);
    }
}
