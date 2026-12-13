//! Wo Tonfeder seine Dateien ablegt.
//!
//! macOS: `~/Library/Application Support/PhononDiktat` — derselbe Ordner wie
//! die Swift-Fassung, damit Modelle (346 MB) und Verlauf beim Umstieg bleiben.
//! Linux: die XDG-Verzeichnisse. Windows: `%APPDATA%\Tonfeder` für Daten,
//! das Protokoll nach `%LOCALAPPDATA%\Tonfeder`.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Vom Nutzer gewählter Modellordner (Einstellung `modelle_ordner`).
static MODELLE: RwLock<Option<PathBuf>> = RwLock::new(None);

fn umgebung(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn zuhause() -> PathBuf {
    umgebung("HOME")
        .or_else(|| umgebung("USERPROFILE"))
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Portabler Modus: Liegt neben dem Programm eine Datei `portable.txt`, bleibt
/// alles (Einstellungen, Verlauf, Modelle, Protokoll) im Ordner `Daten` daneben —
/// z. B. für einen USB-Stick oder ohne Installation. Gedacht für Windows, wirkt
/// aber überall gleich.
pub fn portabel() -> Option<PathBuf> {
    let ordner = std::env::current_exe().ok()?.parent()?.to_path_buf();
    portabel_in(&ordner)
}

fn portabel_in(ordner: &std::path::Path) -> Option<PathBuf> {
    ordner
        .join("portable.txt")
        .is_file()
        .then(|| ordner.join("Daten"))
}

/// Daten: Modelle, Verlauf, Aufnahmen. `TONFEDER_DATEN` überschreibt (Tests).
pub fn daten() -> PathBuf {
    if let Some(p) = umgebung("TONFEDER_DATEN") {
        return p;
    }
    if let Some(p) = portabel() {
        return p;
    }
    if cfg!(target_os = "macos") {
        zuhause().join("Library/Application Support/PhononDiktat")
    } else if cfg!(target_os = "windows") {
        umgebung("APPDATA").unwrap_or_else(zuhause).join("Tonfeder")
    } else {
        umgebung("XDG_DATA_HOME")
            .unwrap_or_else(|| zuhause().join(".local/share"))
            .join("tonfeder")
    }
}

/// Der Standardordner der Modelle (in den Daten).
pub fn modelle_standard() -> PathBuf {
    daten().join("Models")
}

/// Die Modelle: der gewählte Ordner oder der Standard.
pub fn modelle() -> PathBuf {
    MODELLE
        .read()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(modelle_standard)
}

/// Setzt den Modellordner (`None` = Standard). Zeigt die Wahl auf den Ordner
/// eines einzelnen Modells (`…/Models/phonon-2.5`), gilt sein Elternordner —
/// so findet Tonfeder das Modell, egal welche der beiden Ebenen gewählt wurde.
pub fn modelle_setzen(ordner: Option<PathBuf>, modellordner: &[&str]) {
    let ordner = ordner.map(|p| modelle_wurzel(&p, modellordner));
    if let Ok(mut g) = MODELLE.write() {
        *g = ordner;
    }
}

fn modelle_wurzel(p: &Path, modellordner: &[&str]) -> PathBuf {
    match (p.file_name().and_then(|n| n.to_str()), p.parent()) {
        (Some(name), Some(eltern)) if modellordner.contains(&name) => eltern.to_path_buf(),
        _ => p.to_path_buf(),
    }
}

pub fn modell(ordner: &str) -> PathBuf {
    modelle().join(ordner)
}

pub fn verlauf() -> PathBuf {
    daten().join("history.json")
}

pub fn aufnahmen() -> PathBuf {
    daten().join("Recordings")
}

/// Gespräche (Mitschnitte als Text).
pub fn gespraeche() -> PathBuf {
    daten().join("Gespraeche")
}

/// Mitschriften des Bereichs „Mithören“.
pub fn mitschriften() -> PathBuf {
    daten().join("Mitschriften")
}

/// Einstellungen. Die Swift-Fassung nutzte UserDefaults; hier eine JSON-Datei.
pub fn einstellungen() -> PathBuf {
    if portabel().is_some() {
        return daten().join("settings.json");
    }
    if cfg!(target_os = "linux") {
        umgebung("XDG_CONFIG_HOME")
            .unwrap_or_else(|| zuhause().join(".config"))
            .join("tonfeder/settings.json")
    } else {
        // macOS und Windows legen die Einstellungen zu den Daten.
        daten().join("settings.json")
    }
}

pub fn protokoll() -> PathBuf {
    if let Some(p) = umgebung("TONFEDER_DATEN").or_else(portabel) {
        return p.join("Tonfeder.log");
    }
    if cfg!(target_os = "macos") {
        zuhause().join("Library/Logs/Tonfeder.log")
    } else if cfg!(target_os = "windows") {
        umgebung("LOCALAPPDATA")
            .unwrap_or_else(zuhause)
            .join("Tonfeder/Tonfeder.log")
    } else {
        umgebung("XDG_STATE_HOME")
            .unwrap_or_else(|| zuhause().join(".local/state"))
            .join("tonfeder/Tonfeder.log")
    }
}

/// Ergebnis einer Ordnerübernahme (alter → neuer Name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uebernahme {
    /// Alter Ordner war da und wurde verschoben.
    Verschoben,
    /// Verschieben ging nicht (andere Partition): rekursiv kopiert, der alte
    /// Ordner bleibt stehen.
    Kopiert,
    /// Beide da oder keiner da: nichts angefasst.
    Uebersprungen,
    /// Fehler beim Verschieben und Kopieren: nur protokolliert, nie Absturz.
    Fehlgeschlagen,
}

/// Übernimmt den alten Ordner, wenn es ihn gibt und den neuen noch nicht:
/// erst `rename`, bei Fehler (z. B. andere Partition) rekursiv kopieren und den
/// alten Ordner stehen lassen. Reine Funktion — testbar ohne Umgebungsvariablen.
pub fn uebernehmen(alt: &Path, neu: &Path) -> Uebernahme {
    if !alt.exists() {
        return Uebernahme::Uebersprungen;
    }
    if neu.exists() {
        return Uebernahme::Uebersprungen;
    }
    match std::fs::rename(alt, neu) {
        Ok(()) => Uebernahme::Verschoben,
        Err(_) => match kopieren(alt, neu) {
            Ok(()) => Uebernahme::Kopiert,
            Err(_) => Uebernahme::Fehlgeschlagen,
        },
    }
}

/// Rekursiv kopieren (Dateien und Ordner), für die Fälle, in denen `rename`
/// über Partitionsgrenzen nicht geht.
fn kopieren(von: &Path, nach: &Path) -> std::io::Result<()> {
    if von.is_dir() {
        std::fs::create_dir_all(nach)?;
        for eintrag in std::fs::read_dir(von)? {
            let eintrag = eintrag?;
            kopieren(&eintrag.path(), &nach.join(eintrag.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(von, nach)?;
        Ok(())
    }
}

/// Übernimmt beim ersten Start nach der Umbenennung (DictaFlow → Tonfeder) die
/// alten Ordner. Läuft nicht im portablen Modus und nicht, wenn `TONFEDER_DATEN`
/// gesetzt ist (dann liegt der Ort absichtlich woanders). Fehler werden nur
/// protokolliert, nie abgestürzt. macOS: der Ordner hieß nie DictaFlow.
pub fn alte_ordner_uebernehmen() {
    if umgebung("TONFEDER_DATEN").is_some() || portabel().is_some() {
        return;
    }
    if cfg!(target_os = "windows") {
        let basis = umgebung("APPDATA").unwrap_or_else(zuhause);
        uebernehmen_mit_protokoll(&basis.join("DictaFlow"), &basis.join("Tonfeder"));
    } else if cfg!(target_os = "linux") {
        let daten = umgebung("XDG_DATA_HOME").unwrap_or_else(|| zuhause().join(".local/share"));
        uebernehmen_mit_protokoll(&daten.join("dictaflow"), &daten.join("tonfeder"));
        let einstellungen =
            umgebung("XDG_CONFIG_HOME").unwrap_or_else(|| zuhause().join(".config"));
        uebernehmen_mit_protokoll(
            &einstellungen.join("dictaflow"),
            &einstellungen.join("tonfeder"),
        );
    }
    // macOS braucht nichts: der Datenordner hieß nie DictaFlow (PhononDiktat bleibt).
}

fn uebernehmen_mit_protokoll(alt: &Path, neu: &Path) {
    match uebernehmen(alt, neu) {
        Uebernahme::Verschoben => crate::protokoll::schreiben(&format!(
            "umzug: {} nach {} verschoben",
            alt.display(),
            neu.display()
        )),
        Uebernahme::Kopiert => crate::protokoll::schreiben(&format!(
            "umzug: {} nach {} kopiert (rename ging nicht)",
            alt.display(),
            neu.display()
        )),
        Uebernahme::Fehlgeschlagen => crate::protokoll::schreiben(&format!(
            "umzug: {} ließ sich nicht nach {} übernehmen",
            alt.display(),
            neu.display()
        )),
        Uebernahme::Uebersprungen => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modelle_wurzel_nimmt_den_elternordner_eines_modells() {
        let namen = ["phonon-2.5", "stimmen-campplus"];
        let p = PathBuf::from("/x/Models/phonon-2.5");
        assert_eq!(modelle_wurzel(&p, &namen), PathBuf::from("/x/Models"));
        let p = PathBuf::from("/x/MeineModelle");
        assert_eq!(modelle_wurzel(&p, &namen), p);
    }

    #[test]
    fn portabel_nur_mit_markierungsdatei() {
        let d = std::env::temp_dir().join(format!("tonfeder-portabel-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(portabel_in(&d), None);
        std::fs::write(d.join("portable.txt"), "").unwrap();
        assert_eq!(portabel_in(&d), Some(d.join("Daten")));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn uebernehmen_verschiebt_wenn_nur_alt_da_ist() {
        let d = std::env::temp_dir().join(format!("tonfeder-umzug-a-{}", std::process::id()));
        let alt = d.join("alt");
        let neu = d.join("neu");
        std::fs::create_dir_all(alt.join("unter")).unwrap();
        std::fs::write(alt.join("unter/x.txt"), "inhalt").unwrap();
        let _ = std::fs::remove_dir_all(&neu);

        assert_eq!(uebernehmen(&alt, &neu), Uebernahme::Verschoben);
        assert!(!alt.exists());
        assert_eq!(
            std::fs::read_to_string(neu.join("unter/x.txt")).unwrap(),
            "inhalt"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn uebernehmen_laesst_beide_in_ruhe_wenn_beide_da_sind() {
        let d = std::env::temp_dir().join(format!("tonfeder-umzug-b-{}", std::process::id()));
        let alt = d.join("alt");
        let neu = d.join("neu");
        std::fs::create_dir_all(&alt).unwrap();
        std::fs::write(alt.join("a.txt"), "alt").unwrap();
        std::fs::create_dir_all(&neu).unwrap();
        std::fs::write(neu.join("n.txt"), "neu").unwrap();

        assert_eq!(uebernehmen(&alt, &neu), Uebernahme::Uebersprungen);
        assert!(alt.exists());
        assert_eq!(std::fs::read_to_string(alt.join("a.txt")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(neu.join("n.txt")).unwrap(), "neu");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn uebernehmen_tut_nichts_wenn_alt_fehlt() {
        let d = std::env::temp_dir().join(format!("tonfeder-umzug-c-{}", std::process::id()));
        let alt = d.join("alt");
        let neu = d.join("neu");
        std::fs::create_dir_all(&d).unwrap();

        assert_eq!(uebernehmen(&alt, &neu), Uebernahme::Uebersprungen);
        assert!(!neu.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
