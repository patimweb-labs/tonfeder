//! Das Datenmodell des Fensters — die einzige Wahrheit (AGENTS.md §2.1).
//! Die Ansichten lesen es und liefern Aktionen; was sichtbar ist, folgt aus
//! diesen Feldern, nicht aus Schaltern in der Darstellung.

use std::collections::{HashSet, VecDeque};

use tonfeder_domain::einstellungen::Einstellungen;
use tonfeder_domain::gespraech::Gespraech;
use tonfeder_domain::katalog::{self, Modell as KModell, Motor};
use tonfeder_domain::mithoeren::{Mitschrift, Programm};
use tonfeder_domain::verlauf::Verlauf;

/// Balken der Pegelanzeige.
pub const BALKEN: usize = 72;

/// Was das Hauptfenster zeigt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bildschirm {
    KeinModell,
    Vorbereiten,
    Bereit,
    Aufnahme,
    Erkennt,
    Fertig,
}

/// Wo das gewählte Modell steht.
#[derive(Debug, Clone, PartialEq)]
pub enum MotorStatus {
    /// Nicht auf der Platte.
    Fehlt,
    /// Wird geladen (Download).
    Download {
        anteil: f32,
        text: String,
    },
    /// Prüfsummen werden kontrolliert.
    Pruefen,
    /// Auf der Platte, wird gestartet (beim ersten Mal übersetzt).
    Startet {
        stufe: String,
        seit_s: u64,
    },
    Bereit,
    /// Download oder Prüfung ging schief.
    LadenFehler(String),
    /// Das Modell liegt da, startet aber nicht.
    StartFehler(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemAktion {
    MikrofonEinstellungen,
    Bedienungshilfen,
    ErneutStarten,
    NeuLaden,
}

impl ProblemAktion {
    pub fn titel(self) -> &'static str {
        match self {
            ProblemAktion::MikrofonEinstellungen => "Einstellungen öffnen",
            ProblemAktion::Bedienungshilfen => "Erlauben …",
            ProblemAktion::ErneutStarten => "Erneut versuchen",
            ProblemAktion::NeuLaden => "Neu laden",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub text: String,
    pub aktion: Option<ProblemAktion>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statistik {
    pub audio_s: f64,
    pub dekodier_ms: f64,
    pub faktor: f64,
}

/// Welcher Bereich in der Seitenleiste gewählt ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Bereich {
    #[default]
    Diktate,
    Gespraeche,
    /// Eine Quelle fortlaufend mitschreiben.
    Mithoeren,
}

/// Zustand des Bereichs „Mithören“: die gezeigte Mitschrift und ob gerade
/// zugehört wird. Pausieren lässt die Mitschrift stehen; der Knopf hängt an.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mithoeren {
    /// Die gezeigte Mitschrift. Leer und ohne Kennung, solange nichts
    /// mitgeschrieben wurde (dann liegt sie auch nicht auf der Platte).
    pub mitschrift: Mitschrift,
    /// Es wird gerade zugehört.
    pub laeuft: bool,
    /// Abschnitte, die gerade erkannt werden: (Beginn, Ende) in ms.
    pub offen: Vec<(u64, u64)>,
    /// Der Titel wird gerade bearbeitet.
    pub titel_bearbeiten: bool,
}

/// Zustand des Gesprächs-Bereichs.
#[derive(Debug, Clone, PartialEq)]
pub enum GespraechZustand {
    /// Startansicht „Gespräch mitschreiben“.
    Start,
    /// Ein Gespräch läuft gerade (mitschreiben).
    Laeuft(GespraechLauf),
    /// Ein beendetes Gespräch wird angesehen.
    Angesehen(Gespraech),
}

/// Ein laufendes Gespräch: das Gespräch selbst plus der flüchtige Zustand.
#[derive(Debug, Clone, PartialEq)]
pub struct GespraechLauf {
    pub gespraech: Gespraech,
    /// Läuft gerade eine Systemton-Spur?
    pub systemton: bool,
    /// Dauer abgeschlossener Aufnahmeabschnitte ohne Pausenzeiten.
    pub versatz_ms: u64,
    pub spuren: [f32; 2],
    pub pausiert: bool,
    /// Warum der Systemton fehlt (z. B. „Systemton auf dem Mac folgt“).
    pub systemton_hinweis: Option<String>,
    /// Abschnitte, die gerade erkannt werden (Anzeige mit „…“).
    pub offen: Vec<OffenerAbschnitt>,
    /// Kommt gerade hörbarer Ton vom Rechner an?
    pub systemton_hoerbar: bool,
}

/// Ein zur Erkennung unterwegs befindlicher Abschnitt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffenerAbschnitt {
    pub sprecher_id: String,
    pub start_ms: u64,
    pub ende_ms: u64,
}

/// Stand des lokalen MCP-Servers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum McpStatus {
    /// Abgeschaltet (Einstellung).
    #[default]
    Aus,
    /// Lauscht unter dieser Adresse.
    Laeuft { adresse: String },
    /// Ließ sich nicht starten (z. B. Port belegt).
    Fehler(String),
}

impl McpStatus {
    /// Die Adresse, unter der der Server gerade lauscht; sonst nichts.
    pub fn adresse(&self) -> Option<&str> {
        match self {
            McpStatus::Laeuft { adresse } => Some(adresse),
            McpStatus::Aus | McpStatus::Fehler(_) => None,
        }
    }
}

#[cfg(test)]
mod mithoeren_tests {
    use super::*;
    use tonfeder_domain::einstellungen::Einstellungen;
    use tonfeder_domain::verlauf::Verlauf;

    fn modell() -> Modell {
        let mut m = Modell::neu(
            Plattform::Linux,
            Motor::Onnx,
            Einstellungen::default(),
            Verlauf::default(),
        );
        m.status = MotorStatus::Bereit;
        m
    }

    #[test]
    fn gespraech_braucht_eine_freie_quelle() {
        let mut m = modell();
        m.gespraech_mikrofon_ich = false;
        assert!(m.gespraech_startbar());
        m.systemton_hinweis = Some("fehlt".into());
        assert!(!m.gespraech_startbar());
        m.systemton_hinweis = None;
        m.einstellungen.gespraech_system = None;
        assert!(!m.gespraech_startbar());
        m.gespraech_mikrofon_ich = true;
        assert!(m.gespraech_startbar());
        m.bildschirm_aufnahme = true;
        assert!(!m.gespraech_startbar());
    }
    #[test]
    fn mithoeren_startet_nur_ohne_andere_aufnahme() {
        let mut m = modell();
        assert!(m.mithoeren_startbar());
        m.bildschirm_aufnahme = true;
        assert!(!m.mithoeren_startbar());
        m.bildschirm_aufnahme = false;
        m.gespraech = GespraechZustand::Laeuft(GespraechLauf {
            versatz_ms: 0,
            spuren: [0.; 2],
            pausiert: false,
            gespraech: Default::default(),
            systemton: false,
            systemton_hinweis: None,
            offen: Vec::new(),
            systemton_hoerbar: false,
        });
        assert!(!m.mithoeren_startbar());
        assert!(m.nimmt_auf());
        m.gespraech = GespraechZustand::Start;
        m.status = MotorStatus::Fehlt;
        assert!(!m.mithoeren_startbar());
    }

    #[test]
    fn laufendes_mithoeren_sperrt_den_modellwechsel_und_zaehlt_als_aufnahme() {
        let mut m = modell();
        assert!(!m.nimmt_auf());
        m.mithoeren.laeuft = true;
        assert!(m.beschaeftigt());
        assert!(m.nimmt_auf());
        assert!(!m.darf_wechseln());
        m.mithoeren.laeuft = false;
        assert!(m.darf_wechseln());
    }

    #[test]
    fn jede_aufnahme_haelt_den_takt_am_laufen() {
        let mut m = modell();
        assert_eq!(m.bildtakt_ms(), None);
        // Egal welcher Bereich gezeigt wird oder ob das Fenster zu ist.
        m.mithoeren.laeuft = true;
        assert_eq!(m.bildtakt_ms(), Some(33));
        m.mithoeren.laeuft = false;
        m.bildschirm_aufnahme = true;
        assert_eq!(m.bildtakt_ms(), Some(33));
        m.bildschirm_aufnahme = false;
        m.erkennt = true;
        assert_eq!(m.bildtakt_ms(), Some(100));
    }

    #[test]
    fn uhr_zeigt_die_gehoerte_zeit() {
        let mut m = modell();
        m.mithoeren.mitschrift.dauer = 125_000;
        assert_eq!(m.mithoeren_uhr(), "02:05");
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::McpStatus;

    #[test]
    fn adresse_nur_wenn_er_laeuft() {
        let laeuft = McpStatus::Laeuft {
            adresse: "http://127.0.0.1:29813/mcp".into(),
        };
        assert_eq!(laeuft.adresse(), Some("http://127.0.0.1:29813/mcp"));
        assert_eq!(McpStatus::Aus.adresse(), None);
        assert_eq!(McpStatus::Fehler("Port belegt".into()).adresse(), None);
    }
}

/// Stand des Selbst-Aktualisierens (nach dem Muster von mcp-quiver).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum UpdateLage {
    /// Noch nicht gefragt.
    #[default]
    Unbekannt,
    /// Fragt gerade bei GitHub nach.
    Sucht,
    /// Nichts Neueres.
    Aktuell,
    /// Eine neuere Fassung. `hinweis`: warum es keinen Knopf gibt.
    Verfuegbar {
        fassung: String,
        hinweis: Option<&'static str>,
    },
    /// Lädt, prüft oder tauscht.
    Arbeit { schritt: UpdateSchritt, anteil: f32 },
    /// Getauscht; Tonfeder startet gleich neu.
    Neustart { fassung: String },
    /// Fragen oder Einspielen gescheitert.
    Fehler(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSchritt {
    Laedt,
    Prueft,
}

/// Welches Popover oder welcher Dialog offen ist — immer höchstens eines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Offen {
    #[default]
    Nichts,
    PttSchnell,
    ModellKopf,
    ModellKarte,
    Sprache,
    Mikrofon,
    VerlaufMenue,
    Chronik,
    VerlaufLeeren,
    ModellLoeschen(&'static str),
    GespraechLoeschen,
    /// Quelle für „Mithören“ wählen.
    MithoerenQuelle,
    MitschriftLoeschen,
    /// Teilnehmer des Gesprächs benennen und zusammenlegen.
    Teilnehmer,
    Einstellungen(Reiter),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reiter {
    #[default]
    Allgemein,
    PushToTalk,
    Modelle,
    Daten,
}

impl Reiter {
    pub const ALLE: [Reiter; 4] = [
        Reiter::Allgemein,
        Reiter::PushToTalk,
        Reiter::Modelle,
        Reiter::Daten,
    ];
    pub fn titel(self) -> &'static str {
        match self {
            Reiter::Allgemein => "Allgemein",
            Reiter::PushToTalk => "Push-to-Talk",
            Reiter::Modelle => "Modelle",
            Reiter::Daten => "Daten",
        }
    }
}

/// Wie das System heißt, auf dem wir laufen — für Texte und Fensterknöpfe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plattform {
    Mac,
    Linux,
    Windows,
}

/// Linux: Stand der Freigabe für Push-to-Talk — Lesezugriff auf `/dev/input`
/// über die Gruppe „input“. Nur unter Linux relevant; auf Mac und Windows
/// bleibt der Wert `Fehlt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FreigabeStand {
    /// Noch nicht eingerichtet (oder abgelehnt).
    #[default]
    Fehlt,
    /// `pkexec` war erfolgreich; die Geräte werden erst nach dem Ab- und
    /// wieder Anmelden lesbar.
    Neuanmeldung,
    /// Geräte sind lesbar.
    Bereit,
}

impl Plattform {
    /// Kurzkennung für die Oberfläche; reicht sie z. B. an
    /// `Taste::titel_fuer` durch.
    pub fn kennung(self) -> &'static str {
        match self {
            Plattform::Mac => "macos",
            Plattform::Linux => "linux",
            Plattform::Windows => "windows",
        }
    }

    /// Zeichnet die Fensterknöpfe selbst statt native (Linux, Windows).
    pub fn eigene_fensterknoepfe(self) -> bool {
        matches!(self, Plattform::Linux | Plattform::Windows)
    }

    /// Die Push-to-Talk-Taste ist hier selbst wählbar (macOS, Windows; unter
    /// Linux über evdev — siehe [`Plattform::kennung`] und `Taste::vorschlaege`).
    pub fn waehlt_taste(self) -> bool {
        matches!(self, Plattform::Mac | Plattform::Linux | Plattform::Windows)
    }
}

#[derive(Debug, Clone)]
pub struct Modell {
    pub plattform: Plattform,
    pub motor: Motor,
    pub einstellungen: Einstellungen,
    pub verlauf: Verlauf,
    /// IDs der Modelle, die vollständig auf der Platte liegen.
    pub installiert: HashSet<&'static str>,
    pub status: MotorStatus,
    /// Modell, dessen Download gerade läuft.
    pub laedt: Option<&'static str>,
    pub bildschirm_aufnahme: bool,
    pub erkennt: bool,
    pub live: bool,
    /// Push-to-Talk-Taste wird gehalten (Aufnahme für eine fremde App).
    pub ptt_gehalten: bool,
    pub ptt_freigabe: bool,
    /// Linux: Stand der evdev-Freigabe (Gruppe „input“).
    pub linux_freigabe: FreigabeStand,
    /// Linux: Stand der globalen Taste beim Desktop-Portal.
    pub portal: tonfeder_domain::ptt::PortalStand,
    /// Laufende Apps (Name, Kennung) für die feste Ziel-App.
    pub laufende_apps: Vec<(String, String)>,
    pub beim_anmelden: bool,
    /// Gibt es ein Symbol in der Menüleiste (dann versteckt Schließen nur)?
    pub leiste: bool,
    /// „Taste aufnehmen“ wartet auf die nächste Taste.
    pub taste_aufnehmen: bool,
    /// Die Anzeige für das Diktieren in andere Apps ist sichtbar.
    pub hud: bool,
    pub sekunden: f64,
    pub pegel: VecDeque<f32>,
    pub transkript: String,
    pub bearbeiten: bool,
    pub statistik: Option<Statistik>,
    pub aktueller_eintrag: Option<String>,
    pub geraete: Vec<String>,
    pub standardgeraet: Option<String>,
    /// Wählbare Ausgabegeräte (Lautsprecher) für den Echo-Filter.
    pub ausgaben: Vec<String>,
    pub problem: Option<Problem>,
    pub hinweis: Option<String>,
    pub offen: Offen,
    pub ziehen: bool,
    pub aufnahmen_groesse: String,
    /// Alte Modellordner (Name, Bytes), die zu keinem Katalog-Modell gehören.
    pub alte_modelle: Vec<(String, u64)>,
    /// Anzeige der Gesamtgröße dieser Ordner (leer = keine).
    pub alte_modelle_text: String,
    /// Der Modellordner zum Anzeigen (Pfad).
    pub modelle_ordner_text: String,
    /// Sekunden seit Start, für Blinken und Pulsieren.
    pub zeit: f64,
    /// Gewählter Bereich (Diktate oder Gespräche).
    pub suche: String,
    pub bereich: Bereich,
    /// Gespeicherte Gespräche, neueste zuerst.
    pub gespraeche: Vec<Gespraech>,
    /// Zustand des Gesprächs-Bereichs.
    pub gespraech: GespraechZustand,
    /// Im beendeten Gespräch wird gerade der Titel bearbeitet.
    pub gespraech_titel_bearbeiten: bool,
    /// „Mein Mikrofon als ‚Ich‘“ in der Startansicht.
    pub gespraech_mikrofon_ich: bool,
    /// Warum der Systemton nicht verfügbar ist (z. B. macOS < 14.2).
    pub systemton_hinweis: Option<String>,
    /// Gespeicherte Mitschriften, neueste zuerst.
    pub mitschriften: Vec<Mitschrift>,
    /// Zustand des Bereichs „Mithören“.
    pub mithoeren: Mithoeren,
    /// Programme, die gerade Ton abspielen (Quellen für „Mithören“).
    pub programme: Vec<Programm>,
    /// Stand des lokalen MCP-Servers.
    pub mcp: McpStatus,
    /// Die laufende Fassung.
    pub version: &'static str,
    /// Stand des Selbst-Aktualisierens.
    pub update: UpdateLage,
}

impl Modell {
    pub fn neu(
        plattform: Plattform,
        motor: Motor,
        einstellungen: Einstellungen,
        verlauf: Verlauf,
    ) -> Self {
        Self {
            plattform,
            motor,
            einstellungen,
            verlauf,
            installiert: HashSet::new(),
            status: MotorStatus::Fehlt,
            laedt: None,
            bildschirm_aufnahme: false,
            erkennt: false,
            live: false,
            ptt_gehalten: false,
            ptt_freigabe: true,
            linux_freigabe: FreigabeStand::Fehlt,
            portal: Default::default(),
            hud: false,
            taste_aufnehmen: false,
            laufende_apps: Vec::new(),
            beim_anmelden: false,
            leiste: false,
            sekunden: 0.0,
            pegel: VecDeque::from(vec![0.0; BALKEN]),
            transkript: String::new(),
            bearbeiten: false,
            statistik: None,
            aktueller_eintrag: None,
            geraete: Vec::new(),
            standardgeraet: None,
            ausgaben: Vec::new(),
            problem: None,
            hinweis: None,
            offen: Offen::Nichts,
            ziehen: false,
            aufnahmen_groesse: String::new(),
            alte_modelle: Vec::new(),
            alte_modelle_text: String::new(),
            modelle_ordner_text: String::new(),
            zeit: 0.0,
            suche: String::new(),
            bereich: Bereich::default(),
            gespraeche: Vec::new(),
            gespraech: GespraechZustand::Start,
            gespraech_titel_bearbeiten: false,
            gespraech_mikrofon_ich: true,
            systemton_hinweis: tonfeder_kern::system::systemton_hinweis().map(str::to_string),
            mitschriften: Vec::new(),
            mithoeren: Mithoeren::default(),
            programme: Vec::new(),
            mcp: McpStatus::default(),
            version: env!("CARGO_PKG_VERSION"),
            update: UpdateLage::default(),
        }
    }

    /// Das gewählte Modell (unbekannte IDs → das empfohlene).
    pub fn modell(&self) -> &'static KModell {
        katalog::finden(self.motor, &self.einstellungen.modell)
            .unwrap_or_else(|| katalog::standard(self.motor))
    }

    pub fn ist_installiert(&self, m: &KModell) -> bool {
        self.installiert.contains(m.id)
    }

    pub fn bildschirm(&self) -> Bildschirm {
        if self.bildschirm_aufnahme {
            return Bildschirm::Aufnahme;
        }
        if self.erkennt {
            return Bildschirm::Erkennt;
        }
        match self.status {
            MotorStatus::Bereit => {
                if self.transkript.is_empty() {
                    Bildschirm::Bereit
                } else {
                    Bildschirm::Fertig
                }
            }
            MotorStatus::Startet { .. } | MotorStatus::Pruefen => Bildschirm::Vorbereiten,
            MotorStatus::StartFehler(_) => Bildschirm::Vorbereiten,
            _ => Bildschirm::KeinModell,
        }
    }

    pub fn bereit(&self) -> bool {
        self.status == MotorStatus::Bereit
    }

    /// Während Aufnahme, Erkennen oder Laden wird das Modell nicht gewechselt.
    pub fn darf_wechseln(&self) -> bool {
        !self.nimmt_auf()
            && !self.erkennt
            && !matches!(
                self.status,
                MotorStatus::Startet { .. } | MotorStatus::Pruefen
            )
    }

    pub fn beschaeftigt(&self) -> bool {
        self.nimmt_auf() || self.erkennt
    }

    /// Läuft gerade irgendeine Aufnahme (Diktat, Gespräch, Mithören)? Dann
    /// startet keine zweite.
    pub fn nimmt_auf(&self) -> bool {
        self.bildschirm_aufnahme
            || self.mithoeren.laeuft
            || matches!(self.gespraech, GespraechZustand::Laeuft(_))
    }

    /// So bald braucht der Takt das nächste Bild, auch ohne Fenster: jede
    /// Aufnahme wird in ihm geschnitten und zur Erkennung gegeben. `None`:
    /// nichts läuft, es reicht, wenn etwas weckt.
    pub fn bildtakt_ms(&self) -> Option<u64> {
        if self.nimmt_auf() {
            Some(33)
        } else if self.erkennt
            || matches!(
                self.status,
                MotorStatus::Startet { .. } | MotorStatus::Download { .. }
            )
        {
            Some(100)
        } else {
            None
        }
    }

    /// Darf „Mithören“ jetzt starten?
    pub fn mithoeren_startbar(&self) -> bool {
        self.bereit()
            && !self.erkennt
            && !self.bildschirm_aufnahme
            && !matches!(self.gespraech, GespraechZustand::Laeuft(_))
    }

    /// Gehörte Zeit der gezeigten Mitschrift als Uhr.
    pub fn mithoeren_uhr(&self) -> String {
        tonfeder_domain::mithoeren::mm_ss(self.mithoeren.mitschrift.dauer)
    }

    pub fn sprache(&self) -> &'static katalog::Sprache {
        katalog::sprache(&self.einstellungen.sprache).unwrap_or(&katalog::SPRACHEN[1])
    }

    /// Das Mikrofon, das tatsächlich benutzt wird.
    pub fn mikrofon(&self) -> Option<&str> {
        match &self.einstellungen.mikrofon {
            Some(name) if self.geraete.iter().any(|g| g == name) => Some(name),
            _ => self.standardgeraet.as_deref(),
        }
    }

    pub fn quellen(&self) -> Vec<(String, Option<tonfeder_domain::mithoeren::Quelle>)> {
        use tonfeder_domain::mithoeren::Quelle;
        let mut liste = vec![("Aus".into(), None)];
        if self.systemton_hinweis.is_some() {
            return liste;
        }
        liste.push((
            if self.plattform == Plattform::Linux {
                "Standardausgang"
            } else {
                "Alle Ausgänge"
            }
            .into(),
            Some(Quelle::default()),
        ));
        liste.extend(self.ausgaben.iter().map(|g| {
            (
                g.clone(),
                Some(Quelle::Ausgang {
                    geraet: Some(g.clone()),
                }),
            )
        }));
        liste.extend(self.programme.iter().map(|p| {
            (
                format!("App · {}", p.name),
                Some(Quelle::Programm(p.clone())),
            )
        }));
        if let Some(q) = self.gespraech_quelle() {
            if !liste.iter().any(|(_, v)| v.as_ref() == Some(q)) {
                liste.push((format!("{} · nicht gefunden", q.titel()), Some(q.clone())));
            }
        }
        liste
    }

    pub fn gespraech_startbar(&self) -> bool {
        self.bereit()
            && !self.beschaeftigt()
            && (self.gespraech_mikrofon_ich || self.gespraech_quelle().is_some())
    }

    pub fn gespraech_quelle(&self) -> Option<&tonfeder_domain::mithoeren::Quelle> {
        self.einstellungen
            .gespraech_system
            .as_ref()
            .filter(|_| self.systemton_hinweis.is_none())
    }

    /// Das Mikrofon für den Gesprächs-Mitschnitt: die eigene Einstellung, oder
    /// als Vorgabe das Diktat-Mikrofon ([`Self::mikrofon`]).
    pub fn gespraech_mikrofon(&self) -> Option<&str> {
        match &self.einstellungen.gespraech_mikrofon {
            Some(name) if self.geraete.iter().any(|g| g == name) => Some(name),
            _ => self.mikrofon(),
        }
    }

    pub fn download_anteil(&self) -> f32 {
        match &self.status {
            MotorStatus::Download { anteil, .. } => *anteil,
            _ => 0.0,
        }
    }

    pub fn uhr(&self) -> String {
        let s = self.sekunden.max(0.0) as u64;
        format!("{:02}:{:02}", s / 60, s % 60)
    }

    pub fn pegel_schieben(&mut self, wert: f32) {
        self.pegel.pop_front();
        self.pegel.push_back(wert);
    }
}
