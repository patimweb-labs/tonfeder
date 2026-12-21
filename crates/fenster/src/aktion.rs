//! Was eine Ansicht auslösen kann. Die Ansicht entscheidet nichts; sie meldet
//! nur, und `logik` führt aus.

use tonfeder_domain::einstellungen::{Einfuegen, Taste};

use crate::modell::{Bereich, Offen, ProblemAktion};

#[derive(Debug, Clone, PartialEq)]
pub enum Aktion {
    AufnahmeUmschalten,
    AufnahmeVerwerfen,
    /// Ein Modell wählen (lädt es, wenn es da ist; sonst nur auswählen).
    ModellWaehlen(&'static str),
    ModellLaden,
    DownloadAbbrechen,
    ModellLoeschen(&'static str),
    AlteModelleEntfernen,
    MotorNeuStarten,
    ModellNeuLaden,
    Kopieren,
    Sichern(tonfeder_domain::export::Format),
    BearbeitenUmschalten,
    TranskriptGeaendert(String),
    VerlaufSuche(String),
    VerlaufWaehlen(String),
    VerlaufKopieren(String),
    VerlaufLoeschen(String),
    VerlaufLeeren,
    AufnahmenZeigen,
    AufnahmenLoeschen,
    ModellordnerZeigen,
    /// Eigenen Modellordner im Dateidialog wählen.
    ModellordnerWaehlen,
    /// Zurück zum Standardordner.
    ModellordnerStandard,
    ProtokollOeffnen,
    Oeffnen(Offen),
    Schliessen,
    Sprache(String),
    Mikrofon(Option<String>),
    PttAn(bool),
    PttTaste(Taste),
    TasteAufnehmen(bool),
    ZielApp(Option<(String, String)>),
    FokusZurueck(bool),
    Ton(bool),
    EchoFiltern(bool),
    EchoAusgabe(Option<String>),
    BeimAnmelden(bool),
    EinfuegenArt(Einfuegen),
    EnterDanach(bool),
    AufnahmenBehalten(bool),
    AufnahmenBehaltenTage(Option<u32>),
    VerlaufBehaltenTage(Option<u32>),
    AnzeigeBeimDiktieren(bool),
    Thema(String),
    ProblemWeg,
    ProblemLoesen(ProblemAktion),
    FreigabeAnfragen,
    /// Linux: den Dialog des Desktops für die Portal-Taste erneut öffnen
    /// (Fallback, wenn evdev nicht lesbar ist).
    PortalNeuFragen,
    /// Linux: Kurzbefehl des Desktops statt Lesezugriff nutzen (an/aus).
    LinuxKurzbefehl(bool),
    NeuStarten,
    DateiTranskribieren(std::path::PathBuf),
    DateiWaehlen,
    TestEinfuegen,
    BereichWaehlen(Bereich),
    GespraechNeu,
    GespraechStarten,
    GespraechPause,
    GespraechSystem(Option<tonfeder_domain::mithoeren::Quelle>),
    GespraechMikrofonIch(bool),
    GespraechMikrofon(Option<String>),
    GespraechBeenden,
    GespraechOeffnen(String),
    GespraechTitel(String),
    GespraechTitelBearbeiten(bool),
    GespraechKopieren,
    GespraechLoeschen,
    /// Sprecher (Kennung) bekommt einen Namen, so wie getippt.
    SprecherName(String, String),
    /// Sprecher `von` geht in `nach` auf (nur im fertigen Gespräch).
    SprecherZusammenlegen(String, String),
    GespraecheZeigen,
    /// Mithören starten bzw. pausieren (nur per Maus, nie per Taste).
    MithoerenUmschalten,
    MithoerenQuelle(tonfeder_domain::mithoeren::Quelle),
    /// Die Liste der Programme neu einlesen.
    ProgrammeAktualisieren,
    /// Eine neue, leere Mitschrift beginnen.
    MitschriftNeu,
    MitschriftOeffnen(String),
    MitschriftTitel(String),
    MitschriftTitelBearbeiten(bool),
    MitschriftKopieren,
    MitschriftLoeschen,
    GespraecheBehaltenTage(Option<u32>),
    /// Lokalen MCP-Server an- oder abschalten.
    McpAn(bool),
    /// Die Adresse des laufenden Servers in die Zwischenablage.
    McpAdresseKopieren,
    /// Befehl für Claude Code (mit Token) in die Zwischenablage.
    McpBefehlKopieren,
    /// Nur das Token in die Zwischenablage (z. B. für quiver).
    McpTokenKopieren,
    /// Neues Token erzeugen (alte Einträge in Clients gelten nicht mehr).
    McpTokenNeu,
    /// Jetzt bei GitHub nach einer neuen Fassung fragen.
    UpdateSuchen,
    /// Die neue Fassung laden, prüfen, tauschen und neu starten.
    UpdateEinspielen,
    /// Neue Fassungen im Leerlauf selbst einspielen.
    UpdateAuto(bool),
    Fenster(FensterBefehl),
}

/// Fensterknöpfe für Linux, wo Tonfeder sie selbst zeichnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FensterBefehl {
    Ziehen,
    Minimieren,
    Maximieren,
    Schliessen,
}
