//! Der Verlauf der Diktate.
//!
//! Das Dateiformat ist das der Swift-Fassung (`history.json`: `id`, `text`,
//! `seconds`, `factor`, `date` als Sekunden seit 2001-01-01, `spark`), damit
//! ein vorhandener Verlauf nach dem Umstieg weiter da ist.

use serde::{Deserialize, Serialize};

/// Höchstens so viele Einträge bleiben.
pub const GRENZE: usize = 30;
/// Sekunden zwischen 1970-01-01 und 2001-01-01 (Apples Bezugsdatum).
pub const APPLE_EPOCHE: f64 = 978_307_200.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Eintrag {
    pub id: String,
    pub text: String,
    /// Länge der Aufnahme in Sekunden.
    pub seconds: f64,
    /// Wievielfache Echtzeit die Erkennung lief.
    pub factor: f64,
    /// Sekunden seit 2001-01-01 (Swift `Date`).
    pub date: f64,
    /// Pegel für die kleine Welle in der Liste, 0…1.
    #[serde(default)]
    pub spark: Vec<f32>,
}

impl Eintrag {
    pub fn unix_sekunden(&self) -> f64 {
        self.date + APPLE_EPOCHE
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verlauf {
    pub eintraege: Vec<Eintrag>,
}

impl Verlauf {
    /// Neuester Eintrag zuerst; über der Grenze fällt der älteste weg.
    pub fn hinzufuegen(&mut self, eintrag: Eintrag) {
        self.eintraege.insert(0, eintrag);
        self.eintraege.truncate(GRENZE);
    }

    pub fn entfernen(&mut self, id: &str) -> bool {
        let vorher = self.eintraege.len();
        self.eintraege.retain(|e| e.id != id);
        self.eintraege.len() != vorher
    }

    /// Entfernt Einträge, deren Aufnahme älter als `tage` Tage ist (relativ
    /// zu `jetzt_unix`, Unix-Sekunden); gibt die Zahl der entfernten zurück.
    /// Genau `tage` Tage alte Einträge bleiben erhalten.
    pub fn veraltete_entfernen(&mut self, jetzt_unix: f64, tage: u32) -> usize {
        let schwelle = jetzt_unix - f64::from(tage) * 86_400.0;
        let vorher = self.eintraege.len();
        self.eintraege.retain(|e| e.unix_sekunden() >= schwelle);
        vorher - self.eintraege.len()
    }

    /// Ändert den Text eines Eintrags (Bearbeiten im Hauptfenster).
    pub fn text_setzen(&mut self, id: &str, text: &str) -> bool {
        match self.eintraege.iter_mut().find(|e| e.id == id) {
            Some(e) if e.text != text => {
                e.text = text.to_string();
                true
            }
            _ => false,
        }
    }

    pub fn finden(&self, id: &str) -> Option<&Eintrag> {
        self.eintraege.iter().find(|e| e.id == id)
    }

    pub fn aus_json(text: &str) -> Result<Self, String> {
        let mut eintraege: Vec<Eintrag> = serde_json::from_str(text).map_err(|e| e.to_string())?;
        eintraege.truncate(GRENZE);
        Ok(Self { eintraege })
    }

    pub fn als_json(&self) -> String {
        serde_json::to_string(&self.eintraege).unwrap_or_else(|_| "[]".into())
    }
}

/// Wie „08:37“, „Gestern“ oder „03.11.“ in der Liste — relativ zu `jetzt`
/// (beides Unix-Sekunden, Ortszeit-Verschiebung in Sekunden).
pub fn zeitpunkt(unix: f64, jetzt: f64, versatz: i64) -> String {
    let tag = |s: f64| (s as i64 + versatz).div_euclid(86_400);
    let (t, h) = (tag(unix), tag(jetzt));
    if t == h {
        let s = (unix as i64 + versatz).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
    } else if t == h - 1 {
        "Gestern".into()
    } else {
        let (_, m, d) = zivil(t);
        format!("{d:02}.{m:02}.")
    }
}

/// Tag seit 1970 → (Jahr, Monat, Tag), nach Howard Hinnant.
fn zivil(tage: i64) -> (i64, u32, u32) {
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// „0:14“ — Länge einer Aufnahme.
pub fn dauer(sekunden: f64) -> String {
    let s = sekunden.round().max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

use crate::{gespraech::Gespraech, mithoeren::Mitschrift};

pub enum Dokument<'a> {
    Diktat(&'a Eintrag),
    Gespraech(&'a Gespraech),
    Mitschrift(&'a Mitschrift),
}

pub fn gemeinsam<'a>(
    verlauf: &'a Verlauf,
    gespraeche: &'a [Gespraech],
    mitschriften: &'a [Mitschrift],
    suche: &str,
) -> Vec<Dokument<'a>> {
    let suche = suche.trim().to_lowercase();
    let passt = |s: &str| suche.is_empty() || s.to_lowercase().contains(&suche);
    let mut alle = Vec::new();
    for e in &verlauf.eintraege {
        if passt(&e.text) {
            alle.push((e.unix_sekunden(), Dokument::Diktat(e)));
        }
    }
    for g in gespraeche {
        if passt(&g.titel) || passt(&g.quelle) || g.abschnitte.iter().any(|a| passt(&a.text)) {
            alle.push((g.beginn as f64, Dokument::Gespraech(g)));
        }
    }
    for m in mitschriften {
        if passt(&m.titel) || passt(&m.quelle) || m.absaetze.iter().any(|a| passt(&a.text)) {
            alle.push((m.beginn as f64, Dokument::Mitschrift(m)));
        }
    }
    alle.sort_by(|a, b| b.0.total_cmp(&a.0));
    alle.into_iter().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str) -> Eintrag {
        Eintrag {
            id: id.into(),
            text: id.into(),
            seconds: 1.0,
            factor: 50.0,
            date: 0.0,
            spark: vec![],
        }
    }

    fn e_unix(id: &str, unix: f64) -> Eintrag {
        let mut eintrag = e(id);
        eintrag.date = unix - APPLE_EPOCHE;
        eintrag
    }

    #[test]
    fn gemeinsamer_verlauf_mischt_zeitformate_und_sucht() {
        let v = Verlauf {
            eintraege: vec![e_unix("a", 200.)],
        };
        let g = [Gespraech {
            beginn: 300,
            titel: "Projekt".into(),
            ..Default::default()
        }];
        let ms = [Mitschrift::neu("m".into(), 100, "Alt".into())];
        assert!(matches!(
            gemeinsam(&v, &g, &ms, "").as_slice(),
            [
                Dokument::Gespraech(_),
                Dokument::Diktat(_),
                Dokument::Mitschrift(_)
            ]
        ));
        assert_eq!(gemeinsam(&v, &g, &ms, "PROJEKT").len(), 1);
    }
    #[test]
    fn neuester_zuerst_und_grenze() {
        let mut v = Verlauf::default();
        for i in 0..GRENZE + 5 {
            v.hinzufuegen(e(&i.to_string()));
        }
        assert_eq!(v.eintraege.len(), GRENZE);
        assert_eq!(v.eintraege[0].id, (GRENZE + 4).to_string());
    }

    #[test]
    fn liest_das_swift_format() {
        let json = r#"[{"id":"6F9619FF-8B86-D011-B42D-00C04FC964FF","text":"Hallo","seconds":2.5,"factor":61.2,"date":786000000.5,"spark":[0.1,0.5]}]"#;
        let v = Verlauf::aus_json(json).unwrap();
        assert_eq!(v.eintraege[0].text, "Hallo");
        assert_eq!(Verlauf::aus_json(&v.als_json()).unwrap(), v);
    }

    #[test]
    fn text_setzen_meldet_nur_echte_aenderungen() {
        let mut v = Verlauf::default();
        v.hinzufuegen(e("a"));
        assert!(!v.text_setzen("a", "a"));
        assert!(v.text_setzen("a", "neu"));
        assert!(!v.text_setzen("fehlt", "x"));
        assert!(v.entfernen("a"));
        assert!(v.eintraege.is_empty());
    }

    #[test]
    fn zeitpunkte() {
        let jetzt = 1_764_673_200.0; // 2025-12-02 11:00 UTC
        assert_eq!(zeitpunkt(jetzt - 3600.0, jetzt, 0), "10:00");
        assert_eq!(zeitpunkt(jetzt - 86_400.0, jetzt, 0), "Gestern");
        assert_eq!(zeitpunkt(jetzt - 3.0 * 86_400.0, jetzt, 0), "29.11.");
        assert_eq!(dauer(14.4), "0:14");
        assert_eq!(dauer(75.0), "1:15");
    }

    #[test]
    fn veraltete_entfernen_respektiert_die_grenze() {
        let jetzt = 1_000_000_000.0;
        let tage = 2u32;
        let tag = 86_400.0;
        let mut v = Verlauf::default();
        v.hinzufuegen(e_unix("jetzt", jetzt));
        v.hinzufuegen(e_unix("genau", jetzt - f64::from(tage) * tag));
        v.hinzufuegen(e_unix("knapp", jetzt - f64::from(tage) * tag + 1.0));
        v.hinzufuegen(e_unix("alt", jetzt - f64::from(tage) * tag - 1.0));
        v.hinzufuegen(e_unix("uralt", jetzt - 10.0 * tag));
        let n = v.veraltete_entfernen(jetzt, tage);
        assert_eq!(n, 2);
        let ids: Vec<&str> = v.eintraege.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&"jetzt"));
        assert!(ids.contains(&"genau"));
        assert!(ids.contains(&"knapp"));
        assert!(!ids.contains(&"alt"));
        assert!(!ids.contains(&"uralt"));
    }

    #[test]
    fn veraltete_entfernen_ohne_eintraege() {
        let mut v = Verlauf::default();
        assert_eq!(v.veraltete_entfernen(0.0, 2), 0);
    }
}
