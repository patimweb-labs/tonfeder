//! Mithören: eine Quelle fortlaufend mitschreiben — ein Mikrofon, alles was
//! ein Ausgang abspielt, oder nur ein Programm (etwa der Browser). Anders als
//! beim Diktat wächst der Text weiter, wenn man pausiert und wieder startet;
//! eine [`Mitschrift`] endet erst, wenn man eine neue beginnt.
//!
//! Hier steht nur das Datenmodell und was sich daran rechnen lässt. Welche
//! Geräte und Programme es gibt und wie man ihnen zuhört, weiß `kern`.

use serde::{Deserialize, Serialize};

/// Version des Dateiformats einer Mitschrift.
pub const FORMAT: u32 = 1;

/// Wem zugehört wird.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "lowercase")]
pub enum Quelle {
    /// Ein Eingabegerät (Mikrofon, Line-in); `None` = Standard des Systems.
    Eingang { geraet: Option<String> },
    /// Was ein Ausgabegerät abspielt; `None` = alles, was der Rechner abspielt.
    Ausgang { geraet: Option<String> },
    /// Nur der Ton eines Programms.
    Programm(Programm),
}

impl Default for Quelle {
    /// Was man beim Mithören meistens will: alles, was der Rechner abspielt.
    fn default() -> Self {
        Quelle::Ausgang { geraet: None }
    }
}

/// Ein Programm, das Ton abspielt. `kennung` bleibt über Neustarts gleich
/// (macOS: Bundle-ID, Windows: Programmdatei, Linux: Programmname bzw.
/// Programm und Strom); `name` ist nur zum Anzeigen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Programm {
    pub kennung: String,
    pub name: String,
}

/// Grobe Art einer Quelle, für Symbole und Überschriften.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Eingang,
    Ausgang,
    Programm,
}

impl Quelle {
    pub fn art(&self) -> Art {
        match self {
            Quelle::Eingang { .. } => Art::Eingang,
            Quelle::Ausgang { .. } => Art::Ausgang,
            Quelle::Programm(_) => Art::Programm,
        }
    }

    /// Anzeigename, z. B. „Alles, was der Rechner abspielt“ oder „Firefox“.
    pub fn titel(&self) -> String {
        match self {
            Quelle::Eingang { geraet: None } => "Standard-Mikrofon".into(),
            Quelle::Eingang { geraet: Some(g) } | Quelle::Ausgang { geraet: Some(g) } => g.clone(),
            Quelle::Ausgang { geraet: None } => "Alles, was der Rechner abspielt".into(),
            Quelle::Programm(p) => p.name.clone(),
        }
    }

    /// Kurze Beschreibung der Art („Eingang“, „Ausgang“, „Programm“).
    pub fn art_titel(&self) -> &'static str {
        match self.art() {
            Art::Eingang => "Eingang",
            Art::Ausgang => "Ausgang",
            Art::Programm => "Programm",
        }
    }

    /// Spielt die Quelle den Ton des Rechners ab (Ausgang, Programm)? Dann
    /// braucht sie den Systemton und darf keine Hinweisklänge hören.
    pub fn ist_systemton(&self) -> bool {
        !matches!(self, Quelle::Eingang { .. })
    }
}

/// Ein erkannter Absatz der Mitschrift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Absatz {
    /// Beginn in Millisekunden Hörzeit seit Beginn der Mitschrift (Pausen
    /// zählen nicht mit).
    pub start_ms: u64,
    pub ende_ms: u64,
    pub text: String,
}

/// Eine fortlaufende Mitschrift, wie sie auf der Platte liegt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mitschrift {
    pub format: u32,
    /// Eindeutige Kennung (UUID).
    pub id: String,
    pub titel: String,
    /// Beginn in Sekunden seit 1970 (Unix-Zeit).
    pub beginn: u64,
    /// Gehörte Zeit in Millisekunden, über alle Pausen hinweg.
    pub dauer: u64,
    /// Zuletzt benutzte Quelle (Anzeigename).
    pub quelle: String,
    pub absaetze: Vec<Absatz>,
}

impl Default for Mitschrift {
    fn default() -> Self {
        Self {
            format: FORMAT,
            id: String::new(),
            titel: String::new(),
            beginn: 0,
            dauer: 0,
            quelle: String::new(),
            absaetze: Vec::new(),
        }
    }
}

impl Mitschrift {
    pub fn neu(id: String, beginn: u64, titel: String) -> Self {
        Self {
            id,
            beginn,
            titel,
            ..Default::default()
        }
    }

    /// Noch nichts mitgeschrieben?
    pub fn ist_leer(&self) -> bool {
        self.absaetze.is_empty()
    }

    /// Fügt einen erkannten Absatz an seiner Zeit ein. Leerer Text fällt weg;
    /// ein Absatz mit demselben Beginn wird ersetzt, nicht verdoppelt.
    pub fn hinzufuegen(&mut self, start_ms: u64, ende_ms: u64, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.absaetze.retain(|a| a.start_ms != start_ms);
        let pos = self.absaetze.partition_point(|a| a.start_ms < start_ms);
        self.absaetze.insert(
            pos,
            Absatz {
                start_ms,
                ende_ms: ende_ms.max(start_ms),
                text: text.to_string(),
            },
        );
    }

    /// Fließtext ohne Zeiten, ein Absatz je Zeile — zum Kopieren.
    pub fn als_text(&self) -> String {
        self.absaetze
            .iter()
            .map(|a| a.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Markdown mit Titel, Quelle und Zeitmarken.
    pub fn als_markdown(&self) -> String {
        let mut aus = format!("# {}\n\n", self.titel);
        if !self.quelle.is_empty() {
            aus.push_str(&format!("_Quelle: {}_\n\n", self.quelle));
        }
        for a in &self.absaetze {
            aus.push_str(&format!("**{}** {}\n\n", mm_ss(a.start_ms), a.text));
        }
        aus
    }

    /// Ein Dateiname für „Als Markdown sichern“: der Titel ohne Zeichen, die
    /// Dateisysteme nicht mögen.
    pub fn dateiname(&self) -> String {
        let sauber: String = self
            .titel
            .chars()
            .map(|c| match c {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                c if c.is_control() => '-',
                c => c,
            })
            .collect();
        let sauber = sauber.trim();
        if sauber.is_empty() {
            "Mitschrift.md".into()
        } else {
            format!("{sauber}.md")
        }
    }

    pub fn als_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// Liest eine Mitschrift; fehlende Felder bekommen ihre Voreinstellung.
    pub fn aus_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|f| f.to_string())
    }
}

/// Titel einer neuen Mitschrift aus Datum und Uhrzeit (Ortszeit), etwa
/// „Mitschrift 13.12. 14:03“. `versatz_s`: Ortszeit minus UTC.
pub fn titel_fuer(beginn: u64, versatz_s: i64) -> String {
    let lokal = beginn as i64 + versatz_s;
    let tage = lokal.div_euclid(86_400);
    let sek = lokal.rem_euclid(86_400);
    let (_, monat, tag) = datum_aus_tagen(tage);
    format!(
        "Mitschrift {tag:02}.{monat:02}. {:02}:{:02}",
        sek / 3600,
        sek % 3600 / 60
    )
}

/// Jahr, Monat, Tag aus Tagen seit 1970-01-01 (proleptisch gregorianisch).
fn datum_aus_tagen(tage: i64) -> (i64, u32, u32) {
    // Nach Howard Hinnant, „civil_from_days“.
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let tag = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let jahr = yoe + era * 400 + i64::from(monat <= 2);
    (jahr, monat, tag)
}

/// „mm:ss“ bzw. „h:mm:ss“ ab einer Stunde.
pub fn mm_ss(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quelle_titel_und_art() {
        assert_eq!(Quelle::default().titel(), "Alles, was der Rechner abspielt");
        assert_eq!(Quelle::default().art(), Art::Ausgang);
        assert_eq!(
            Quelle::Eingang { geraet: None }.titel(),
            "Standard-Mikrofon"
        );
        let p = Quelle::Programm(Programm {
            kennung: "org.mozilla.firefox".into(),
            name: "Firefox".into(),
        });
        assert_eq!(p.titel(), "Firefox");
        assert_eq!(p.art_titel(), "Programm");
        assert!(p.ist_systemton());
        assert!(!Quelle::Eingang { geraet: None }.ist_systemton());
    }

    #[test]
    fn quelle_ueberlebt_json() {
        for q in [
            Quelle::Eingang { geraet: None },
            Quelle::Ausgang {
                geraet: Some("Kopfhörer".into()),
            },
            Quelle::Programm(Programm {
                kennung: "firefox.exe".into(),
                name: "Firefox".into(),
            }),
        ] {
            let text = serde_json::to_string(&q).unwrap();
            assert_eq!(serde_json::from_str::<Quelle>(&text).unwrap(), q);
        }
    }

    #[test]
    fn absaetze_kommen_in_zeitfolge_und_ohne_doppelte() {
        let mut m = Mitschrift::default();
        m.hinzufuegen(5_000, 7_000, " zwei ");
        m.hinzufuegen(1_000, 3_000, "eins");
        m.hinzufuegen(9_000, 9_500, "   ");
        m.hinzufuegen(5_000, 7_000, "zwei, neu erkannt");
        let texte: Vec<_> = m.absaetze.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(texte, ["eins", "zwei, neu erkannt"]);
        assert_eq!(m.als_text(), "eins\n\nzwei, neu erkannt");
    }

    #[test]
    fn ende_liegt_nie_vor_dem_beginn() {
        let mut m = Mitschrift::default();
        m.hinzufuegen(4_000, 1_000, "x");
        assert_eq!(m.absaetze[0].ende_ms, 4_000);
    }

    #[test]
    fn markdown_mit_quelle_und_zeiten() {
        let mut m = Mitschrift::neu("id".into(), 0, "Vortrag".into());
        m.quelle = "Firefox".into();
        m.hinzufuegen(65_000, 70_000, "Hallo");
        assert_eq!(
            m.als_markdown(),
            "# Vortrag\n\n_Quelle: Firefox_\n\n**01:05** Hallo\n\n"
        );
    }

    #[test]
    fn dateiname_ohne_verbotene_zeichen() {
        let mut m = Mitschrift::neu("id".into(), 0, "Mitschrift 13.12. 14:03".into());
        assert_eq!(m.dateiname(), "Mitschrift 13.12. 14-03.md");
        m.titel = "  ".into();
        assert_eq!(m.dateiname(), "Mitschrift.md");
    }

    #[test]
    fn json_hin_und_zurueck_und_tolerant() {
        let mut m = Mitschrift::neu("abc".into(), 1_765_000_000, "T".into());
        m.hinzufuegen(0, 1_000, "a");
        m.dauer = 1_000;
        assert_eq!(Mitschrift::aus_json(&m.als_json()).unwrap(), m);
        // Fehlende Felder: Voreinstellung statt Fehler.
        let alt = Mitschrift::aus_json(r#"{"id":"x"}"#).unwrap();
        assert_eq!(alt.id, "x");
        assert_eq!(alt.format, FORMAT);
        assert!(alt.ist_leer());
    }

    #[test]
    fn titel_aus_datum() {
        // 2026-12-13 13:03 UTC, Ortszeit +1 h.
        let beginn = 1_797_166_980;
        assert_eq!(titel_fuer(beginn, 3_600), "Mitschrift 13.12. 14:03");
        // Über Mitternacht in die Ortszeit.
        assert_eq!(
            titel_fuer(1_797_206_400 - 60, 3_600),
            "Mitschrift 14.12. 00:59"
        );
        assert_eq!(datum_aus_tagen(0), (1970, 1, 1));
        assert_eq!(datum_aus_tagen(19_782), (2024, 2, 29));
    }

    #[test]
    fn zeiten() {
        assert_eq!(mm_ss(0), "00:00");
        assert_eq!(mm_ss(65_400), "01:05");
        assert_eq!(mm_ss(3_725_000), "1:02:05");
    }
}
