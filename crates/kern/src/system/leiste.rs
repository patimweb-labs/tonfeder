//! Das Symbol in der Menüleiste (macOS) bzw. im Infobereich (Linux, über
//! StatusNotifierItem): Aufnahme starten/stoppen, Fenster zeigen, Beenden.
//! So läuft Tonfeder mit geschlossenem Fenster weiter.
//!
//! Das Symbol ist die Feder: auf dem Mac eine Vorlage, die das System passend
//! zur Menüleiste färbt; sonst schwarz im hellen und weiß im dunklen Modus
//! ([`Leiste::dunkel_setzen`]).

use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::protokoll;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeistenBefehl {
    Umschalten,
    Zeigen,
    Beenden,
}

/// Die Feder, schwarz (hell) und weiß (dunkel), je 44 × 44 px.
const FEDER_SCHWARZ: &[u8] = include_bytes!("../../../../packaging/icons/leiste.png");
const FEDER_WEISS: &[u8] = include_bytes!("../../../../packaging/icons/leiste-weiss.png");

fn feder(dunkel: bool) -> Option<Icon> {
    let daten = if dunkel { FEDER_WEISS } else { FEDER_SCHWARZ };
    let bild = image::load_from_memory(daten).ok()?.into_rgba8();
    let (b, h) = bild.dimensions();
    Icon::from_rgba(bild.into_raw(), b, h).ok()
}

pub struct Leiste {
    symbol: TrayIcon,
    /// Zuletzt gesetzte Farbe (`true` = weiße Feder).
    dunkel: bool,
    aufnahme: MenuItem,
    ids: [MenuId; 3],
    ereignisse: Receiver<MenuId>,
}

impl Leiste {
    /// Muss auf dem Haupt-Thread laufen, während die Ereignisschleife läuft.
    pub fn neu(wecken: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let icon = feder(false)?;
        let aufnahme = MenuItem::new("Aufnahme starten", true, None);
        let zeigen = MenuItem::new("Tonfeder zeigen", true, None);
        let beenden = MenuItem::new("Tonfeder beenden", true, None);
        let menue = Menu::new();
        menue.append(&aufnahme).ok()?;
        menue.append(&zeigen).ok()?;
        menue.append(&PredefinedMenuItem::separator()).ok()?;
        menue.append(&beenden).ok()?;
        let (tx, ereignisse) = channel();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let _ = tx.send(e.id);
            wecken();
        }));
        // macOS färbt eine Vorlage passend zur Menüleiste; Linux nimmt das Bild so.
        #[cfg(target_os = "macos")]
        let bauer = TrayIconBuilder::new().with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let bauer = TrayIconBuilder::new().with_icon(icon);
        let symbol = match bauer
            .with_tooltip("Tonfeder")
            .with_menu(Box::new(menue))
            .build()
        {
            Ok(s) => s,
            Err(f) => {
                protokoll!("leiste: kein Symbol ({f})");
                return None;
            }
        };
        let ids = [
            aufnahme.id().clone(),
            zeigen.id().clone(),
            beenden.id().clone(),
        ];
        Some(Self {
            symbol,
            dunkel: false,
            aufnahme,
            ids,
            ereignisse,
        })
    }

    /// Färbt die Feder zum Modus des Systems: weiß bei dunkel, sonst schwarz.
    /// Auf dem Mac färbt das System die Vorlage selbst — dort ohne Wirkung.
    pub fn dunkel_setzen(&mut self, dunkel: bool) {
        if dunkel == self.dunkel {
            return;
        }
        self.dunkel = dunkel;
        if cfg!(target_os = "macos") {
            return;
        }
        if let Err(f) = self.symbol.set_icon(feder(dunkel)) {
            protokoll!("leiste: Symbol nicht umgefärbt ({f})");
        }
    }

    pub fn befehle(&self) -> Vec<LeistenBefehl> {
        let mut aus = Vec::new();
        while let Ok(id) = self.ereignisse.try_recv() {
            if id == self.ids[0] {
                aus.push(LeistenBefehl::Umschalten);
            } else if id == self.ids[1] {
                aus.push(LeistenBefehl::Zeigen);
            } else if id == self.ids[2] {
                aus.push(LeistenBefehl::Beenden);
            }
        }
        aus
    }

    pub fn aufnahme_anzeigen(&self, laeuft: bool) {
        self.aufnahme.set_text(if laeuft {
            "Aufnahme beenden"
        } else {
            "Aufnahme starten"
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mittlere Helligkeit der deckenden Pixel und deren Anzahl.
    fn deckend(daten: &[u8]) -> (f32, usize) {
        let bild = image::load_from_memory(daten).unwrap().into_rgba8();
        assert_eq!(bild.dimensions(), (44, 44));
        let px: Vec<_> = bild.pixels().filter(|p| p[3] > 200).collect();
        let summe: f32 = px
            .iter()
            .map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
            .sum();
        (summe / px.len().max(1) as f32, px.len())
    }

    #[test]
    fn feder_schwarz_und_weiss() {
        let (schwarz, n_schwarz) = deckend(FEDER_SCHWARZ);
        let (weiss, n_weiss) = deckend(FEDER_WEISS);
        assert!(schwarz < 10.0, "schwarz: {schwarz}");
        assert!(weiss > 245.0, "weiß: {weiss}");
        // Dieselbe Form, nur umgefärbt; und sichtbar groß.
        assert_eq!(n_schwarz, n_weiss);
        assert!(n_schwarz > 200);
        assert!(feder(true).is_some() && feder(false).is_some());
    }
}
