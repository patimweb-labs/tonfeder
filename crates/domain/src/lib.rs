//! Das Datenmodell von Tonfeder und alles, was sich daran ohne Gerät rechnen
//! lässt. Keine Ein- und Ausgabe, keine Plattform: Unterschiede zwischen macOS
//! und Linux kommen als Daten herein (`Motor`).

pub mod aktualisierung;
pub mod einstellungen;
pub mod export;
pub mod gespraech;
pub mod katalog;
pub mod klang;
pub mod mcp;
pub mod mithoeren;
pub mod pausen;
pub mod ptt;
pub mod text;
pub mod verlauf;
