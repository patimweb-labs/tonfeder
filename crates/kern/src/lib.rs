//! Alles, was Tonfeder mit Geräten und Dateien tut. Das Fenster ruft diese
//! Funktionen auf, kennt aber keine Einzelheiten der Plattform: wo sich macOS
//! und Linux unterscheiden, steht das hier (und nur hier) hinter `cfg`.

pub mod aec;
pub mod aktualisierung;
pub mod aufnahme;
pub mod aufraeumen;
pub mod dateien;
pub mod einzeln;
pub mod gespraeche;
pub mod laden;
pub mod mcp;
pub mod mitschnitt;
pub mod mitschriften;
pub mod pfade;
pub mod protokoll;
pub mod speicher;
pub mod stimmen;
pub mod system;
