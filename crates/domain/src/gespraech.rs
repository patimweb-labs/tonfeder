//! Gespräche (Teams-Calls u. ä.) mitschreiben: das Datenmodell und die reine
//! Zusammenführ-Logik. Keine Ein- und Ausgabe — hier wird nur gerechnet.
//!
//! Ein Gespräch ist eine Folge von [`Abschnitt`]en, geordnet nach Zeit. Zwei
//! Spuren liefern sie: das Mikrofon („Ich“) und der Systemton („Andere“).
//! [`zusammenfuehren`] ordnet beide Spuren nach Startzeit und verwirft
//! Echo-Duplikate: Kommt das, was über die Boxen läuft, auch ins Mikrofon,
//! entsteht derselbe Text zweimal — der „Ich“-Abschnitt ist dann nur das Echo
//! des „Andere“-Abschnitts und fällt weg.
//!
//! Das Dateiformat ist versioniert (`format: 1`) und rückwärts-tolerant: ein
//! Leser nimmt unbekannte oder fehlende Felder an, statt zu scheitern. Die
//! Beschreibung steht in `docs/gespraech-format.md` — sie wird von einem
//! externen MCP-Werkzeug gelesen, also bitte nicht ohne Anpassung dort ändern.

use serde::{Deserialize, Serialize};

/// Version des Dateiformats. Bleibt 1, bis sich die Felder inkompatibel ändern.
pub const FORMAT: u32 = 1;

/// Sprecher-Kennung „Ich“ (das eigene Mikrofon).
pub const ICH: &str = "ich";
/// Sprecher-Kennung „Andere“ (der Systemton) — Etappe 2 benennt sie.
pub const ANDERE: &str = "andere";

/// Eine Person im Gespräch. In Etappe 1 gibt es genau zwei: „Ich“ und
/// „Andere“; die Sprechererkennung (Person 1, 2, …) folgt in Etappe 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprecher {
    /// Eindeutige Kennung; in Etappe 1 `"ich"` und `"andere"`.
    pub id: String,
    /// Anzeigename; `None` heißt: noch nicht benannt (Etappe 2).
    #[serde(default)]
    pub name: Option<String>,
    /// Ist das der Nutzer selbst (das Mikrofon)?
    pub ist_ich: bool,
    /// Index in die Personenfarben 0…6 (0 = Akzentfarbe „Ich“).
    pub farbe_index: u8,
}

/// Ein fertig erkannter Abschnitt einer Spur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Abschnitt {
    /// Beginn in Millisekunden seit `Gespraech::beginn`.
    pub start_ms: u64,
    /// Ende in Millisekunden seit `Gespraech::beginn`.
    pub ende_ms: u64,
    /// Verweis auf `Sprecher::id`.
    pub sprecher_id: String,
    pub text: String,
}

/// Ein mitgeschriebenes Gespräch, wie es auf der Platte liegt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gespraech {
    /// Formatversion (aktuell [`FORMAT`]).
    pub format: u32,
    /// Eindeutige Kennung (UUID).
    pub id: String,
    pub titel: String,
    /// Beginn in Sekunden seit 1970-01-01 (Unix-Zeit).
    pub beginn: u64,
    /// Gesamtdauer in Millisekunden.
    pub dauer: u64,
    /// Beschreibt, was mitgeschrieben wurde (z. B. „Alles“).
    pub quelle: String,
    pub abschnitte: Vec<Abschnitt>,
    pub sprecher: Vec<Sprecher>,
}

impl Default for Gespraech {
    fn default() -> Self {
        Self {
            format: FORMAT,
            id: String::new(),
            titel: String::new(),
            beginn: 0,
            dauer: 0,
            quelle: String::new(),
            abschnitte: Vec::new(),
            sprecher: standard_sprecher(),
        }
    }
}

/// Die beiden Sprecher der Etappe 1.
pub fn standard_sprecher() -> Vec<Sprecher> {
    vec![
        Sprecher {
            id: ICH.into(),
            name: Some("Ich".into()),
            ist_ich: true,
            farbe_index: 0,
        },
        Sprecher {
            id: ANDERE.into(),
            name: None,
            ist_ich: false,
            farbe_index: 1,
        },
    ]
}

/// Präfix der erkannten Stimmen auf der Systemton-Spur: `person-1`, `person-2`, …
pub const PERSON: &str = "person-";

/// Kennung der n-ten erkannten Stimme (ab 1).
pub fn person_id(n: usize) -> String {
    format!("{PERSON}{n}")
}

/// Der Sprecher-Eintrag der n-ten erkannten Stimme: „Person n“, eigene Farbe
/// (1…6, 0 bleibt „Ich“).
pub fn person_sprecher(n: usize) -> Sprecher {
    Sprecher {
        id: person_id(n),
        name: Some(format!("Person {n}")),
        ist_ich: false,
        farbe_index: (1 + (n.saturating_sub(1) % 6)) as u8,
    }
}

/// Ab dieser Ähnlichkeit (Kosinus) gilt eine Stimm-Signatur als dieselbe Person.
pub const STIMME_GLEICH: f32 = 0.5;
/// Darunter ist eine kurze Äußerung zu unsicher für eine Zuordnung: sie geht
/// an die zuletzt Sprechende.
pub const STIMME_SCHWACH: f32 = 0.3;
/// Erst ab dieser Länge (s) darf eine Äußerung eine neue Person anlegen —
/// kurze Einwürfe („ja“, „mhm“) haben zu wenig Stimme dafür.
pub const STIMME_NEU_AB_S: f32 = 1.5;
/// Mehr Personen legt die Zuordnung nicht an.
pub const STIMMEN_MAX: usize = 8;

/// Ordnet die Abschnitte einer Spur laufend Personen zu (Online-Clustering
/// über Stimm-Signaturen): ähnlichste bekannte Stimme, sonst eine neue Person.
/// Rein — die Signaturen rechnet die Erkennung.
#[derive(Debug, Clone, Default)]
pub struct Stimmen {
    /// Je Person der normierte Mittelwert ihrer Signaturen und deren Anzahl.
    zentren: Vec<(Vec<f32>, u32)>,
    zuletzt: Option<usize>,
}

fn normiert(v: &[f32]) -> Option<Vec<f32>> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (n.is_finite() && n > 1e-6).then(|| v.iter().map(|x| x / n).collect())
}

fn kosinus(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Stimmen {
    /// Wie viele Personen bisher erkannt sind.
    pub fn anzahl(&self) -> usize {
        self.zentren.len()
    }

    /// Die Person (ab 1) für eine Äußerung von `sekunden` Länge. Ohne
    /// Signatur (zu kurz, Fehler) gilt die zuletzt Sprechende.
    pub fn zuordnen(&mut self, signatur: Option<&[f32]>, sekunden: f32) -> usize {
        let Some(sig) = signatur.and_then(normiert) else {
            return self.zuletzt_oder_erste();
        };
        let beste = self
            .zentren
            .iter()
            .enumerate()
            .map(|(i, (z, _))| (i, kosinus(z, &sig)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let i = match beste {
            Some((i, wert)) if wert >= STIMME_GLEICH => {
                self.lernen(i, &sig);
                i
            }
            _ if sekunden >= STIMME_NEU_AB_S && self.zentren.len() < STIMMEN_MAX => {
                self.zentren.push((sig, 1));
                self.zentren.len() - 1
            }
            Some((i, wert)) if wert >= STIMME_SCHWACH || self.zuletzt.is_none() => i,
            Some(_) => return self.zuletzt_oder_erste(),
            None => {
                // Die allererste Äußerung legt Person 1 an, egal wie kurz.
                self.zentren.push((sig, 1));
                0
            }
        };
        self.zuletzt = Some(i);
        i + 1
    }

    fn zuletzt_oder_erste(&mut self) -> usize {
        let i = self.zuletzt.unwrap_or(0);
        if self.zentren.is_empty() {
            // Noch keine Stimme bekannt: Person 1 ohne Zentrum (lernt später).
            self.zuletzt = Some(0);
            return 1;
        }
        i + 1
    }

    fn lernen(&mut self, i: usize, sig: &[f32]) {
        if let Some((z, n)) = self.zentren.get_mut(i) {
            let gewicht = (*n).min(20) as f32;
            for (a, b) in z.iter_mut().zip(sig) {
                *a = (*a * gewicht + b) / (gewicht + 1.0);
            }
            if let Some(neu) = normiert(z) {
                *z = neu;
            }
            *n += 1;
        }
    }
}

impl Gespraech {
    /// Liest JSON; fehlende oder unbekannte Felder nehmen die Voreinstellung an.
    pub fn aus_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    pub fn als_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// Der Anzeigename eines Sprechers: „Ich“, der gesetzte Name oder
    /// „Andere“ als Rückfall der Etappe 1.
    /// Sorgt dafür, dass eine erkannte Person (`person-n`) in der Sprecherliste
    /// steht. Sobald Personen erkannt werden, fällt der Platzhalter „Andere“
    /// weg, solange kein Abschnitt ihn nutzt.
    pub fn sprecher_sicherstellen(&mut self, id: &str) {
        let Some(n) = id
            .strip_prefix(PERSON)
            .and_then(|n| n.parse::<usize>().ok())
        else {
            return;
        };
        if !self.sprecher.iter().any(|s| s.id == id) {
            self.sprecher.push(person_sprecher(n));
            self.sprecher.sort_by_key(|s| {
                (
                    !s.ist_ich,
                    s.id.strip_prefix(PERSON)
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(0),
                )
            });
        }
        if !self.abschnitte.iter().any(|a| a.sprecher_id == ANDERE) {
            self.sprecher.retain(|s| s.id != ANDERE);
        }
    }

    /// Gibt einem Sprecher einen Namen, so wie getippt (Leerzeichen bleiben,
    /// damit man weitertippen kann). Leer heißt: die Vorgabe gilt
    /// („Person n“) — siehe [`Gespraech::sprecher_name`]. „Ich“ bleibt „Ich“.
    pub fn sprecher_umbenennen(&mut self, id: &str, name: &str) {
        if let Some(s) = self.sprecher.iter_mut().find(|s| s.id == id && !s.ist_ich) {
            s.name = Some(name.to_string());
        }
    }

    /// Legt zwei Sprecher zusammen, wenn die Stimmerkennung eine Person
    /// aufgeteilt hat: alle Abschnitte von `von` gehören danach `nach`, `von`
    /// verschwindet aus der Liste. „Ich“ wird nie zusammengelegt.
    pub fn sprecher_zusammenlegen(&mut self, von: &str, nach: &str) {
        let gueltig = |id: &str| self.sprecher.iter().any(|s| s.id == id && !s.ist_ich);
        if von == nach || !gueltig(von) || !gueltig(nach) {
            return;
        }
        for a in &mut self.abschnitte {
            if a.sprecher_id == von {
                a.sprecher_id = nach.to_string();
            }
        }
        self.sprecher.retain(|s| s.id != von);
    }

    /// Wie viele Abschnitte ein Sprecher hat.
    pub fn abschnitte_von(&self, id: &str) -> usize {
        self.abschnitte
            .iter()
            .filter(|a| a.sprecher_id == id)
            .count()
    }

    pub fn sprecher_name(&self, id: &str) -> String {
        if let Some(n) = self
            .sprecher
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.name.as_deref())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            return n.to_string();
        }
        if id == ANDERE {
            return "Andere".into();
        }
        id.strip_prefix(PERSON)
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| person_sprecher(n).name)
            .unwrap_or_else(|| id.to_string())
    }
}

/// Schwelle der normalisierten Wortähnlichkeit, ab der zwei Abschnitte als
/// „fast gleich“ gelten (Echo).
pub const ECHO_SCHWELLE: f32 = 0.8;

/// Liegen zwei aufeinanderfolgende Abschnitte desselben Sprechers so eng
/// beieinander, bilden sie eine Blase; ab dieser Lücke beginnt eine neue.
pub const BLASEN_LUECKE_MS: u64 = 1_500;

/// Eine Sprechblase: ein oder mehrere aufeinanderfolgende Abschnitte desselben
/// Sprechers, die eng beieinander liegen. Die Ansicht zeichnet nur — welche
/// Abschnitte zusammengehören, entscheidet [`blasen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blase {
    pub sprecher_id: String,
    /// Beginn des ersten Abschnitts.
    pub start_ms: u64,
    /// Ende des letzten Abschnitts.
    pub ende_ms: u64,
    /// Texte der Abschnitte, mit Leerzeichen verbunden.
    pub text: String,
}

/// Fasst nach Startzeit geordnete Abschnitte zu Blasen zusammen: aufeinander-
/// folgende Abschnitte desselben Sprechers nur dann in einer Blase, wenn die
/// Lücke zum vorigen Abschnitt unter [`BLASEN_LUECKE_MS`] liegt. Sprecherwechsel
/// oder eine längere Pause beginnen eine neue Blase mit eigener Zeit.
pub fn blasen(abschnitte: &[Abschnitt]) -> Vec<Blase> {
    let mut aus: Vec<Blase> = Vec::new();
    for a in abschnitte {
        match aus.last_mut() {
            Some(b)
                if b.sprecher_id == a.sprecher_id
                    && a.start_ms.saturating_sub(b.ende_ms) < BLASEN_LUECKE_MS =>
            {
                b.ende_ms = a.ende_ms;
                if !a.text.is_empty() {
                    if !b.text.is_empty() {
                        b.text.push(' ');
                    }
                    b.text.push_str(&a.text);
                }
            }
            _ => aus.push(Blase {
                sprecher_id: a.sprecher_id.clone(),
                start_ms: a.start_ms,
                ende_ms: a.ende_ms,
                text: a.text.clone(),
            }),
        }
    }
    aus
}

/// Normalisierte Wortähnlichkeit zweier Texte, 0…1. Gezählt werden Wörter
/// (kleingeschrieben, Satzzeichen abgetrennt); das Maß ist der Sørensen-Dice-
/// Koeffizient über Wort-Häufigkeiten: `2 · |A ∩ B| / (|A| + |B|)`.
pub fn wortaenlichkeit(a: &str, b: &str) -> f32 {
    use std::collections::HashMap;
    let woerter = |t: &str| -> HashMap<String, u32> {
        let mut h = HashMap::new();
        for w in t
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            *h.entry(w.to_string()).or_insert(0) += 1;
        }
        h
    };
    let (x, y) = (woerter(a), woerter(b));
    let (na, nb): (u32, u32) = (x.values().sum(), y.values().sum());
    if na == 0 && nb == 0 {
        return 1.0;
    }
    if na == 0 || nb == 0 {
        return 0.0;
    }
    let gemeinsam: u32 = x.iter().map(|(w, c)| c.min(y.get(w).unwrap_or(&0))).sum();
    2.0 * gemeinsam as f32 / (na + nb) as f32
}

/// Liegen zwei Abschnitte zeitlich übereinander (mindestens eine Millisekunde)?
fn ueberlappen(a: &Abschnitt, b: &Abschnitt) -> bool {
    a.start_ms < b.ende_ms && b.start_ms < a.ende_ms
}

/// Führt die Abschnitte zweier Spuren zusammen: nach Startzeit geordnet, und
/// Echo-Duplikate verworfen. Ein „Ich“-Abschnitt, der zeitlich über einem
/// „Andere“-Abschnitt liegt und dessen Text fast gleich ist (Wortähnlichkeit
/// ≥ [`ECHO_SCHWELLE`]), gilt als Echo und fällt weg — der „Andere“-Abschnitt
/// ist die Quelle, das Mikrofon hat ihn nur mitgehört.
pub fn zusammenfuehren(mikro: Vec<Abschnitt>, system: Vec<Abschnitt>) -> Vec<Abschnitt> {
    let mut alle = mikro;
    let andere = system.clone();
    alle.extend(system);
    alle.sort_by_key(|a| a.start_ms);
    alle.into_iter()
        .filter(|a| {
            if a.sprecher_id != ICH {
                return true;
            }
            !andere
                .iter()
                .any(|b| ueberlappen(a, b) && wortaenlichkeit(&a.text, &b.text) >= ECHO_SCHWELLE)
        })
        .collect()
}

/// Eine stille Gegenstelle ist kein Gerätefehler. Nur warnen, nie
/// deswegen eine laufende Aufnahme abbrechen.
pub fn signalwarnung(ms: u64, daten: bool, gehoert: bool) -> Option<&'static str> {
    match (ms, daten, gehoert) {
        (_, _, true) | (0..=4999, _, _) => None,
        (_, false, _) => {
            Some("Noch keine Audiodaten vom Rechner. Prüfe den Ausgang der Gesprächs-App.")
        }
        (10000.., true, _) => Some(
            "Bisher kein hörbarer Systemton. Wenn jemand spricht, prüfe den gewählten Ausgang.",
        ),
        _ => None,
    }
}

#[test]
fn stille_und_ausbleibende_daten_unterscheiden() {
    assert_eq!(signalwarnung(4999, false, false), None);
    assert!(signalwarnung(5000, false, false).is_some());
    assert_eq!(signalwarnung(5000, true, false), None);
    assert!(signalwarnung(10000, true, false).is_some());
    assert_eq!(signalwarnung(12000, true, true), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(sprecher: &str, start: u64, ende: u64, text: &str) -> Abschnitt {
        Abschnitt {
            start_ms: start,
            ende_ms: ende,
            sprecher_id: sprecher.into(),
            text: text.into(),
        }
    }

    #[test]
    fn rundlauf_durch_json() {
        let g = Gespraech {
            id: "ABC".into(),
            titel: "Jour fixe".into(),
            beginn: 1_700_000_000,
            dauer: 42_000,
            quelle: "Alles".into(),
            abschnitte: vec![a(ICH, 0, 1_000, "Hallo")],
            ..Default::default()
        };
        let zurueck = Gespraech::aus_json(&g.als_json()).unwrap();
        assert_eq!(zurueck, g);
        assert_eq!(zurueck.format, 1);
    }

    #[test]
    fn fehlende_felder_nehmen_die_voreinstellung() {
        let g = Gespraech::aus_json(r#"{ "id": "X", "titel": "T" }"#).unwrap();
        assert_eq!(g.format, FORMAT);
        assert_eq!(g.dauer, 0);
        assert_eq!(g.sprecher, standard_sprecher());
        assert!(g.abschnitte.is_empty());
    }

    #[test]
    fn kaputtes_json_ist_ein_fehler() {
        assert!(Gespraech::aus_json("{ nein").is_err());
    }

    #[test]
    fn wortaenlichkeit_misst_normalisiert() {
        assert!((wortaenlichkeit("das ist ein Test", "Das ist ein Test!") - 1.0).abs() < 1e-6);
        assert_eq!(wortaenlichkeit("", ""), 1.0);
        assert_eq!(wortaenlichkeit("hallo", ""), 0.0);
        // 2·1/3 ≈ 0,667
        let teil = wortaenlichkeit("hallo welt", "hallo");
        assert!((teil - 2.0 / 3.0).abs() < 1e-3, "{teil}");
        // Verschiedene Wörter: 0
        assert_eq!(wortaenlichkeit("eins zwei", "drei vier"), 0.0);
    }

    #[test]
    fn zusammenfuehren_ordnet_nach_startzeit() {
        let mikro = vec![a(ICH, 0, 500, "eins"), a(ICH, 2_000, 3_000, "drei")];
        let system = vec![a(ANDERE, 800, 1_800, "zwei")];
        let aus = zusammenfuehren(mikro, system);
        let folge: Vec<&str> = aus.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(folge, vec!["eins", "zwei", "drei"]);
    }

    #[test]
    fn echo_duplikat_des_ich_wird_verworfen() {
        // Derselbe Text als „Andere“ (Quelle) und als „Ich“ (Echo), zeitlich
        // überlappend: das Echo fällt weg, die Quelle bleibt.
        let system = vec![a(
            ANDERE,
            1_000,
            4_000,
            "Gut dann fangen wir mit dem Release an",
        )];
        let mikro = vec![a(
            ICH,
            1_200,
            4_200,
            "gut dann fangen wir mit dem release an",
        )];
        let aus = zusammenfuehren(mikro, system);
        assert_eq!(aus.len(), 1);
        assert_eq!(aus[0].sprecher_id, ANDERE);
    }

    #[test]
    fn ich_bleibt_wenn_der_text_anders_ist() {
        let system = vec![a(ANDERE, 1_000, 4_000, "Gut dann fangen wir an")];
        let mikro = vec![a(ICH, 1_200, 4_200, "Ich hätte da noch eine Frage")];
        let aus = zusammenfuehren(mikro, system);
        assert_eq!(aus.len(), 2);
        assert!(aus.iter().any(|a| a.sprecher_id == ICH));
    }

    #[test]
    fn ich_bleibt_ohne_zeitliche_ueberlappung() {
        // Fast gleicher Text, aber kein Überlappen: beides bleibt.
        let system = vec![a(ANDERE, 0, 1_000, "Hallo zusammen")];
        let mikro = vec![a(ICH, 1_500, 2_500, "Hallo zusammen")];
        let aus = zusammenfuehren(mikro, system);
        assert_eq!(aus.len(), 2);
    }

    fn stimme(seed: u32, rauschen: f32, n: u32) -> Vec<f32> {
        // Eine „Stimme“ ist eine feste Richtung, jede Äußerung weicht etwas ab.
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        let mut basis = Vec::new();
        for _ in 0..64 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            basis.push((x as f32 / u32::MAX as f32) * 2.0 - 1.0);
        }
        let mut y = n.wrapping_mul(97) ^ seed | 1;
        basis
            .iter()
            .map(|b| {
                y ^= y << 13;
                y ^= y >> 17;
                y ^= y << 5;
                b + rauschen * ((y as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn stimmen_trennt_zwei_personen() {
        let mut s = Stimmen::default();
        let folge = [1u32, 2, 1, 1, 2, 2, 1, 2];
        let erkannt: Vec<usize> = folge
            .iter()
            .enumerate()
            .map(|(k, &p)| s.zuordnen(Some(&stimme(p, 0.3, k as u32)), 3.0))
            .collect();
        assert_eq!(erkannt, vec![1, 2, 1, 1, 2, 2, 1, 2]);
        assert_eq!(s.anzahl(), 2);
    }

    #[test]
    fn stimmen_drei_personen_stabil() {
        let mut s = Stimmen::default();
        for k in 0..30u32 {
            let p = k % 3 + 1;
            assert_eq!(s.zuordnen(Some(&stimme(p + 10, 0.4, k)), 2.0), p as usize);
        }
        assert_eq!(s.anzahl(), 3);
    }

    #[test]
    fn kurzer_einwurf_legt_keine_neue_person_an() {
        let mut s = Stimmen::default();
        assert_eq!(s.zuordnen(Some(&stimme(1, 0.2, 0)), 3.0), 1);
        // Fremde Stimme, aber nur 0,6 s: keine neue Person.
        assert_eq!(s.zuordnen(Some(&stimme(2, 0.2, 1)), 0.6), 1);
        assert_eq!(s.anzahl(), 1);
        // Lang genug: Person 2.
        assert_eq!(s.zuordnen(Some(&stimme(2, 0.2, 2)), 2.0), 2);
    }

    #[test]
    fn ohne_signatur_zaehlt_die_zuletzt_sprechende() {
        let mut s = Stimmen::default();
        assert_eq!(s.zuordnen(None, 0.5), 1);
        assert_eq!(s.zuordnen(Some(&stimme(1, 0.2, 0)), 3.0), 1);
        assert_eq!(s.zuordnen(Some(&stimme(2, 0.2, 1)), 3.0), 2);
        assert_eq!(s.zuordnen(None, 0.4), 2);
        assert_eq!(s.zuordnen(Some(&[0.0; 64]), 3.0), 2);
    }

    #[test]
    fn hoechstens_stimmen_max_personen() {
        let mut s = Stimmen::default();
        for k in 0..20u32 {
            let p = s.zuordnen(Some(&stimme(100 + k, 0.0, 0)), 3.0);
            assert!(p <= STIMMEN_MAX);
        }
        assert_eq!(s.anzahl(), STIMMEN_MAX);
    }

    #[test]
    fn person_sprecher_heisst_person_n_mit_eigener_farbe() {
        let p = person_sprecher(3);
        assert_eq!(p.id, "person-3");
        assert_eq!(p.name.as_deref(), Some("Person 3"));
        assert!(!p.ist_ich);
        assert_eq!(p.farbe_index, 3);
        assert_eq!(person_sprecher(7).farbe_index, 1);
        assert!((1..=6).contains(&person_sprecher(1).farbe_index));
    }

    #[test]
    fn erkannte_person_ersetzt_den_platzhalter() {
        let mut g = Gespraech::default();
        g.sprecher_sicherstellen("person-2");
        g.sprecher_sicherstellen("person-1");
        g.sprecher_sicherstellen("person-1");
        let ids: Vec<&str> = g.sprecher.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec![ICH, "person-1", "person-2"]);
        assert_eq!(g.sprecher_name("person-2"), "Person 2");
        // „Ich“ und Unbekanntes ändern nichts.
        g.sprecher_sicherstellen(ICH);
        g.sprecher_sicherstellen("x");
        assert_eq!(g.sprecher.len(), 3);
    }

    #[test]
    fn platzhalter_bleibt_solange_er_genutzt_wird() {
        let mut g = Gespraech::default();
        g.abschnitte.push(a(ANDERE, 0, 1_000, "alt"));
        g.sprecher_sicherstellen("person-1");
        assert!(g.sprecher.iter().any(|s| s.id == ANDERE));
    }

    #[test]
    fn standard_sprecher_hat_ich_und_andere() {
        let s = standard_sprecher();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].id, ICH);
        assert!(s[0].ist_ich);
        assert_eq!(s[1].id, ANDERE);
        assert!(!s[1].ist_ich);
    }

    #[test]
    fn blasen_fasst_eng_aufeinanderfolgende_abschnitte_zusammen() {
        // Derselbe Sprecher, Lücke < 1,5 s: eine Blase mit verbundenem Text.
        let abschnitte = vec![
            a(ICH, 0, 1_000, "Ja,"),
            a(ICH, 2_000, 3_500, "Donnerstag passt."),
        ];
        let b = blasen(&abschnitte);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].sprecher_id, ICH);
        assert_eq!(b[0].start_ms, 0);
        assert_eq!(b[0].ende_ms, 3_500);
        assert_eq!(b[0].text, "Ja, Donnerstag passt.");
    }

    #[test]
    fn blasen_trennt_nach_langer_pause() {
        // Derselbe Sprecher, Lücke ≥ 1,5 s: zwei Blasen mit eigener Zeit.
        let abschnitte = vec![a(ICH, 0, 1_000, "Ja."), a(ICH, 2_600, 4_000, "Später.")];
        let b = blasen(&abschnitte);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].start_ms, 0);
        assert_eq!(b[0].ende_ms, 1_000);
        assert_eq!(b[1].start_ms, 2_600);
        assert_eq!(b[1].ende_ms, 4_000);
    }

    #[test]
    fn blasen_trennt_bei_sprecherwechsel() {
        let abschnitte = vec![a(ICH, 0, 1_000, "Hallo"), a(ANDERE, 1_200, 2_000, "Hi")];
        let b = blasen(&abschnitte);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].sprecher_id, ICH);
        assert_eq!(b[1].sprecher_id, ANDERE);
    }

    #[test]
    fn blasen_leer_ist_leer() {
        assert!(blasen(&[]).is_empty());
    }

    fn mit_personen() -> Gespraech {
        let mut g = Gespraech {
            sprecher: standard_sprecher(),
            ..Default::default()
        };
        for (i, id) in ["ich", "person-1", "person-2", "person-1"]
            .iter()
            .enumerate()
        {
            g.abschnitte.push(Abschnitt {
                start_ms: i as u64 * 1000,
                ende_ms: i as u64 * 1000 + 500,
                sprecher_id: id.to_string(),
                text: format!("t{i}"),
            });
            g.sprecher_sicherstellen(id);
        }
        g
    }

    #[test]
    fn umbenennen_setzt_namen_und_leer_heisst_vorgabe() {
        let mut g = mit_personen();
        g.sprecher_umbenennen("person-1", "  Matthias ");
        assert_eq!(g.sprecher_name("person-1"), "Matthias");
        g.sprecher_umbenennen("person-1", "");
        assert_eq!(g.sprecher_name("person-1"), "Person 1");
        g.sprecher_umbenennen("ich", "Patrick");
        assert_eq!(g.sprecher_name("ich"), "Ich");
    }

    #[test]
    fn zusammenlegen_verschiebt_abschnitte_und_entfernt_sprecher() {
        let mut g = mit_personen();
        g.sprecher_zusammenlegen("person-2", "person-1");
        assert_eq!(g.abschnitte_von("person-1"), 3);
        assert_eq!(g.abschnitte_von("person-2"), 0);
        assert!(!g.sprecher.iter().any(|s| s.id == "person-2"));
    }

    #[test]
    fn zusammenlegen_laesst_ich_und_unbekannte_in_ruhe() {
        let mut g = mit_personen();
        let vorher = g.clone();
        g.sprecher_zusammenlegen("ich", "person-1");
        g.sprecher_zusammenlegen("person-1", "ich");
        g.sprecher_zusammenlegen("person-9", "person-1");
        g.sprecher_zusammenlegen("person-1", "person-1");
        assert_eq!(g, vorher);
    }
}
