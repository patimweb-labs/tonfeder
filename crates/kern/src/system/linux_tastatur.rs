//! Eine eigene virtuelle Tastatur über `/dev/uinput`: drückt Umschalt+Einfg und
//! Enter in der App mit dem Fokus, ohne `ydotoold`. Sie kann nur diese drei
//! Tasten; die liegen auf jedem Tastaturlayout gleich.

use std::sync::Mutex;
use std::time::Duration;

use evdev::uinput::{VirtualDevice, VirtualDeviceBuilder};
use evdev::{AttributeSet, EventType, InputEvent, Key};

/// So heißt das Gerät — daran erkennt die Push-to-Talk-Taste es und übergeht es.
pub(super) const NAME: &str = "Tonfeder Tastatur";

/// So lange braucht der Desktop, bis er ein neues Gerät liest.
const ANMELDEN: Duration = Duration::from_millis(500);
const PAUSE: Duration = Duration::from_millis(8);

/// Bleibt nach dem ersten Drücken angemeldet, damit nur dieses wartet.
static TASTATUR: Mutex<Option<VirtualDevice>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Druck {
    /// Umschalt+Einfg.
    Einfuegen,
    Enter,
}

impl Druck {
    fn tasten(self) -> &'static [Key] {
        match self {
            Druck::Einfuegen => &[Key::KEY_LEFTSHIFT, Key::KEY_INSERT],
            Druck::Enter => &[Key::KEY_ENTER],
        }
    }

    /// (Tastencode, unten) der Reihe nach: alle runter, rückwärts wieder hoch.
    fn folge(self) -> Vec<(u16, bool)> {
        let t = self.tasten();
        let runter = t.iter().map(|k| (k.code(), true));
        runter
            .chain(t.iter().rev().map(|k| (k.code(), false)))
            .collect()
    }

    /// Dieselbe Taste als Argumente für wtype, ydotool oder xdotool.
    pub(super) fn argumente(self, werkzeug: &str) -> Vec<String> {
        let fest: &[&str] = match (werkzeug, self) {
            ("wtype", Druck::Einfuegen) => &["-M", "shift", "-k", "Insert", "-m", "shift"],
            ("wtype", Druck::Enter) => &["-k", "Return"],
            ("ydotool", _) => {
                let folge = self.folge();
                let codes = folge.iter().map(|(c, u)| format!("{c}:{}", u8::from(*u)));
                return std::iter::once("key".to_string()).chain(codes).collect();
            }
            (_, Druck::Einfuegen) => &["key", "--clearmodifiers", "shift+Insert"],
            (_, Druck::Enter) => &["key", "Return"],
        };
        fest.iter().map(|s| s.to_string()).collect()
    }
}

fn anmelden() -> std::io::Result<VirtualDevice> {
    let mut tasten = AttributeSet::<Key>::new();
    for d in [Druck::Einfuegen, Druck::Enter] {
        for k in d.tasten() {
            tasten.insert(*k);
        }
    }
    let geraet = VirtualDeviceBuilder::new()?
        .name(NAME)
        .with_keys(&tasten)?
        .build()?;
    std::thread::sleep(ANMELDEN);
    Ok(geraet)
}

/// Blockiert kurz — nie auf dem Oberflächen-Thread aufrufen.
pub(super) fn druecken(druck: Druck) -> std::io::Result<()> {
    let mut platz = TASTATUR.lock().unwrap_or_else(|f| f.into_inner());
    let mut geraet = match platz.take() {
        Some(g) => g,
        None => anmelden()?,
    };
    for (code, unten) in druck.folge() {
        // Bei einem Fehler wird das Gerät abgemeldet; das löst seine Tasten.
        geraet.emit(&[InputEvent::new(EventType::KEY, code, i32::from(unten))])?;
        std::thread::sleep(PAUSE);
    }
    *platz = Some(geraet);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einfuegen_ist_umschalt_einfg_und_laesst_alles_los() {
        assert_eq!(
            Druck::Einfuegen.folge(),
            vec![(42, true), (110, true), (110, false), (42, false)]
        );
    }

    #[test]
    fn werkzeuge_druecken_dieselbe_taste() {
        assert_eq!(
            Druck::Einfuegen.argumente("ydotool"),
            ["key", "42:1", "110:1", "110:0", "42:0"]
        );
        assert_eq!(
            Druck::Einfuegen.argumente("xdotool"),
            ["key", "--clearmodifiers", "shift+Insert"]
        );
        assert_eq!(Druck::Enter.argumente("ydotool"), ["key", "28:1", "28:0"]);
    }

    /// Braucht `/dev/uinput` und `/dev/input`. Drückt nichts, damit der Test
    /// nichts in fremde Fenster schreibt.
    #[test]
    #[ignore = "braucht Schreibzugriff auf /dev/uinput"]
    fn die_tastatur_meldet_sich_an() {
        let geraet = anmelden().expect("uinput");
        let da = evdev::enumerate().any(|(_, g)| g.name() == Some(NAME));
        drop(geraet);
        assert!(da, "{NAME} fehlt unter /dev/input");
    }
}
