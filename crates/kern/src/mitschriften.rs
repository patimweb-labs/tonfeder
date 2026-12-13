//! Mitschriften des Bereichs „Mithören“ speichern und laden: ein Ordner
//! `Mitschriften/`, je Mitschrift eine Datei `<id>.json`, atomar geschrieben
//! wie die Gespräche. Die Funktionen mit `_in`/`_aus` nehmen den Ordner als
//! Parameter (Tests).

use std::path::Path;

use tonfeder_domain::mithoeren::Mitschrift;

use crate::{pfade, speicher};

pub fn speichern(m: &Mitschrift) -> std::io::Result<()> {
    speichern_in(&pfade::mitschriften(), m)
}

pub fn speichern_in(ordner: &Path, m: &Mitschrift) -> std::io::Result<()> {
    speicher::atomar(&ordner.join(format!("{}.json", m.id)), &m.als_json())
}

/// Alle Mitschriften, neueste zuerst (nach `beginn`).
pub fn auflisten() -> Vec<Mitschrift> {
    auflisten_aus(&pfade::mitschriften())
}

pub fn auflisten_aus(ordner: &Path) -> Vec<Mitschrift> {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return Vec::new();
    };
    let mut liste: Vec<Mitschrift> = eintraege
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|text| Mitschrift::aus_json(&text).ok())
        .filter(|m| !m.id.is_empty())
        .collect();
    liste.sort_by_key(|m| std::cmp::Reverse(m.beginn));
    liste
}

/// Löscht eine Mitschrift; `true`, wenn sie tatsächlich entfernt wurde.
pub fn loeschen(id: &str) -> bool {
    loeschen_aus(&pfade::mitschriften(), id)
}

pub fn loeschen_aus(ordner: &Path, id: &str) -> bool {
    std::fs::remove_file(ordner.join(format!("{id}.json"))).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ordner() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "tonfeder-mitschriften-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d.join("Mitschriften")
    }

    fn mitschrift(id: &str, beginn: u64) -> Mitschrift {
        let mut m = Mitschrift::neu(id.into(), beginn, format!("Mitschrift {id}"));
        m.hinzufuegen(0, 1_000, "Hallo");
        m
    }

    #[test]
    fn schreiben_auflisten_loeschen() {
        let o = ordner();
        speichern_in(&o, &mitschrift("b", 200)).unwrap();
        speichern_in(&o, &mitschrift("a", 100)).unwrap();
        let liste = auflisten_aus(&o);
        assert_eq!(
            liste.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!(liste[1].absaetze[0].text, "Hallo");
        assert!(loeschen_aus(&o, "a"));
        assert!(!loeschen_aus(&o, "a"));
        assert_eq!(auflisten_aus(&o).len(), 1);
        let _ = std::fs::remove_dir_all(o.parent().unwrap());
    }

    #[test]
    fn kaputte_und_namenlose_dateien_fallen_weg() {
        let o = ordner();
        std::fs::create_dir_all(&o).unwrap();
        std::fs::write(o.join("kaputt.json"), "{ nein").unwrap();
        std::fs::write(o.join("leer.json"), "{}").unwrap();
        speichern_in(&o, &mitschrift("gut", 1)).unwrap();
        let liste = auflisten_aus(&o);
        assert_eq!(liste.len(), 1);
        assert_eq!(liste[0].id, "gut");
        let _ = std::fs::remove_dir_all(o.parent().unwrap());
    }

    #[test]
    fn fehlender_ordner_ist_leer() {
        assert!(auflisten_aus(&ordner().join("gibt-es-nicht")).is_empty());
    }
}
