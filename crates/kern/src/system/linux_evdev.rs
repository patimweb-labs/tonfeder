//! Push-to-Talk unter Linux über evdev: die Tastatur- und Mausereignisse
//! direkt aus `/dev/input/event*` lesen, statt über das Desktop-Portal.
//!
//! Der Desktop (KDE/GNOME) kann einzelne Modifikatortasten nicht als
//! „Halten-und-Loslassen“-Kürzel melden (KDE Bug 484525, GNOME erst ab 48).
//! Deshalb liest Tonfeder hier — wie Voxtype oder hyprwhspr — die Geräte
//! selbst. Es wird **nur gelesen**, nie `grab` aufgerufen: andere Programme
//! sehen die Tasten weiterhin.
//!
//! Die Ereignis-Auswertung ist eine reine Funktion ([`Auswerter::melden`]),
//! damit sie ohne Gerät testbar ist (läuft in der Linux-CI).

use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tonfeder_domain::einstellungen::Taste;
use tonfeder_domain::ptt::Ereignis;

use evdev::{Device, EventType};

/// evdev-Codes (KEY_* bzw. BTN_*) der Tasten, die uns etwas angehen.
const KEY_ESC: u16 = 1;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTALT: u16 = 56;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_RIGHTALT: u16 = 100;
const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
const BTN_LINKS: u16 = 272; // BTN_LEFT
const BTN_RECHTS: u16 = 273; // BTN_RIGHT
const BTN_MITTE: u16 = 274; // BTN_MIDDLE
const BTN_SEITE: u16 = 275; // BTN_SIDE
const BTN_EXTRA: u16 = 276; // BTN_EXTRA

/// So lange gilt eine gehaltene Tastaturtaste ohne neues „runter“ (Wiederholung
/// beim Halten) noch als gehalten — wie unter Windows.
const HALTEN_OHNE_WIEDERHOLUNG_MS: u64 = 2_000;

/// Die evdev-Codes der Modifikatortasten. Ein **anderer** Modifikator während
/// des Haltens bricht ein Diktat ab (Kürzel), genau wie unter Windows.
fn ist_modifikator(code: u16) -> bool {
    matches!(
        code,
        KEY_LEFTCTRL | KEY_RIGHTCTRL | KEY_LEFTALT | KEY_RIGHTALT | KEY_LEFTMETA | KEY_RIGHTMETA
    )
}

/// Abbildung `Taste` → evdev-Code (Part B der Vorgabe). Die vier festen Werte
/// bekommen ihre Linux-Bedeutung; `Tastatur(c)` ist der KEY_*-Code selbst.
fn evdev_code(taste: Taste) -> Option<u16> {
    Some(match taste {
        Taste::WahlLinks => KEY_LEFTALT,
        Taste::WahlRechts => KEY_RIGHTALT,
        Taste::BefehlRechts => KEY_RIGHTCTRL,
        Taste::Fn => KEY_RIGHTMETA,
        Taste::Tastatur(c) => c,
        Taste::Maus(2) => BTN_MITTE,
        Taste::Maus(3) => BTN_SEITE,
        Taste::Maus(4) => BTN_EXTRA,
        Taste::Maus(_) => return None,
    })
}

fn bit(code: u16) -> u128 {
    // Nur für Modifikatortasten (Code < 128), also im Bereich von u128.
    1u128 << (code as u32)
}

/// Reine Auswertung der evdev-Ereignisse. Hält den Zustand (eigene Taste unten,
/// andere Modifikatoren unten) und liefert dieselben [`Ereignis`]se wie Windows.
pub(super) struct Auswerter {
    taste: Taste,
    eigen_code: u16,
    eigen_unten: bool,
    /// Zeit des letzten „runter“ der eigenen Taste (auch Wiederholung) in ms.
    eigen_zuletzt_ms: u64,
    /// Bitmaske der gerade unten liegenden Modifikatortasten.
    mods_unten: u128,
}

impl Auswerter {
    pub(super) fn neu(taste: Taste) -> Option<Self> {
        let eigen_code = evdev_code(taste)?;
        Some(Self {
            taste,
            eigen_code,
            eigen_unten: false,
            eigen_zuletzt_ms: 0,
            mods_unten: 0,
        })
    }

    /// Verarbeitet ein EV_KEY-Ereignis (`wert`: 0 = oben, 1 = unten,
    /// 2 = Wiederholung) und liefert die Meldungen für die PTT-Maschine.
    pub(super) fn melden(&mut self, code: u16, wert: i32, ms: u64) -> Vec<Ereignis> {
        let mut aus = Vec::new();
        if code == self.eigen_code {
            if wert == 0 {
                if ist_modifikator(code) {
                    self.mods_unten &= !bit(code);
                }
                self.eigen_unten = false;
                aus.push(Ereignis::Taste {
                    unten: false,
                    andere: false,
                    ms,
                });
            } else {
                // 1 = unten, 2 = Wiederholung beim Halten. Die Wiederholung ist
                // kein neues Drücken, hält aber den Wächter am Leben.
                self.eigen_zuletzt_ms = ms;
                if wert == 2 {
                    return aus;
                }
                if ist_modifikator(code) {
                    self.mods_unten |= bit(code);
                    let andere = (self.mods_unten & !bit(code)) != 0;
                    self.eigen_unten = true;
                    aus.push(Ereignis::Taste {
                        unten: true,
                        andere,
                        ms,
                    });
                } else if !self.eigen_unten {
                    self.eigen_unten = true;
                    aus.push(Ereignis::Taste {
                        unten: true,
                        andere: self.mods_unten != 0,
                        ms,
                    });
                }
            }
        } else {
            let ist_mod = ist_modifikator(code);
            if ist_mod {
                if wert == 0 {
                    self.mods_unten &= !bit(code);
                } else if wert == 1 {
                    self.mods_unten |= bit(code);
                }
            }
            if wert != 0 && self.eigen_unten {
                if self.taste_ist_modifikator() && ist_mod {
                    aus.push(Ereignis::Modifikator);
                } else {
                    aus.push(Ereignis::Tastendruck {
                        escape: code == KEY_ESC,
                    });
                }
            }
        }
        aus
    }

    fn taste_ist_modifikator(&self) -> bool {
        ist_modifikator(self.eigen_code)
    }

    /// Ist die eigene Taste laut den gesehenen Ereignissen noch unten? Bei
    /// Tastaturtasten zählt zusätzlich, dass die Wiederholung beim Halten noch
    /// kommt (verlorenes Loslassen) — wie unter Windows. `jetzt_ms` in ms.
    pub(super) fn unten(&self, jetzt_ms: u64) -> bool {
        if !self.eigen_unten {
            return false;
        }
        match self.taste {
            Taste::Maus(_) => true,
            _ => jetzt_ms.saturating_sub(self.eigen_zuletzt_ms) <= HALTEN_OHNE_WIEDERHOLUNG_MS,
        }
    }
}

/// Öffnet alle lesbaren Tastatur-/Maus-Geräte (die EV_KEY melden). Ohne die
/// Gruppe „input“ bleibt die Liste leer — genau das, was [`freigabe`] prüft.
fn geraete_oeffnen() -> Vec<Device> {
    evdev::enumerate()
        .filter(|(_, g)| g.supported_keys().is_some())
        // Was Tonfeder selbst drückt, ist keine Taste des Nutzers.
        .filter(|(_, g)| g.name() != Some(super::linux_tastatur::NAME))
        .map(|(_, g)| g)
        .collect()
}

/// Meldet das Gerät Tastaturtasten (Code < 0x100) oder nur Maustasten?
fn ist_tastatur(g: &Device) -> bool {
    g.supported_keys()
        .map(|k| k.iter().any(|key| key.code() < 0x100))
        .unwrap_or(false)
}

/// Mindestens ein Tastatur-Gerät unter `/dev/input` ist lesbar.
pub(super) fn freigabe() -> bool {
    geraete_oeffnen().iter().any(ist_tastatur)
}

fn nonblock(fd: libc::c_int) {
    // SAFETY: gültiger fd; O_NONBLOCK, damit `poll` das Warten übernimmt und
    // `fetch_events` nicht blockiert.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags >= 0 {
        unsafe {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// Wartet auf lesbare Geräte; liefert die Anzahl der bereiten (0 = Zeitüberschreitung).
fn poll(fds: &mut [libc::pollfd], ms: libc::c_int) -> usize {
    // SAFETY: `fds` ist ein gültiger Puffer, `poll` liest nur daraus.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
    if n < 0 {
        0
    } else {
        n as usize
    }
}

/// Die Push-to-Talk-Taste über evdev. Ein eigener Thread liest (nicht blockierend,
/// mit `poll`) alle Geräte und schickt die [`Ereignis`]se über den Kanal.
pub(super) struct Tasten {
    aus: Arc<Mutex<Auswerter>>,
    start: Instant,
    stop: Arc<AtomicBool>,
    faden: Option<std::thread::JoinHandle<()>>,
}

impl Tasten {
    pub(super) fn starten(
        taste: Taste,
        ziel: Sender<Ereignis>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let auswerter = Auswerter::neu(taste)?;
        let aus = Arc::new(Mutex::new(auswerter));
        let stop = Arc::new(AtomicBool::new(false));
        let start = Instant::now();
        let leser = Leser {
            aus: aus.clone(),
            start,
            ziel,
            wecken,
            stop: stop.clone(),
        };
        let faden = std::thread::Builder::new()
            .name("evdev-taste".into())
            .spawn(move || leser.laufen())
            .ok()?;
        Some(Self {
            aus,
            start,
            stop,
            faden: Some(faden),
        })
    }

    /// Zustand aus den gesehenen evdev-Ereignissen (kein GetAsyncKeyState).
    pub(super) fn unten(&self) -> Option<bool> {
        let a = self.aus.lock().ok()?;
        Some(a.unten(self.start.elapsed().as_millis() as u64))
    }
}

impl Drop for Tasten {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(f) = self.faden.take() {
            let _ = f.join();
        }
    }
}

/// Gemeinsamer Leser für [`Tasten`]: poll über alle Geräte, alle paar Sekunden
/// neu einlesen (neu angesteckte Geräte), Drop beendet den Faden sauber.
struct Leser {
    aus: Arc<Mutex<Auswerter>>,
    start: Instant,
    ziel: Sender<Ereignis>,
    wecken: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
}

impl Leser {
    fn laufen(self) {
        let mut letzte = Instant::now();
        let mut geraete = geraete_oeffnen();
        for g in &geraete {
            nonblock(g.as_raw_fd());
        }
        while !self.stop.load(Ordering::SeqCst) {
            if letzte.elapsed() >= Duration::from_secs(3) {
                geraete = geraete_oeffnen();
                for g in &geraete {
                    nonblock(g.as_raw_fd());
                }
                letzte = Instant::now();
            }
            let mut fds: Vec<libc::pollfd> = geraete
                .iter()
                .map(|g| libc::pollfd {
                    fd: g.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                })
                .collect();
            if poll(&mut fds, 400) == 0 {
                continue;
            }
            let ms = self.start.elapsed().as_millis() as u64;
            for (i, g) in geraete.iter_mut().enumerate() {
                if fds[i].revents & libc::POLLIN == 0 {
                    continue;
                }
                let ereignisse = match g.fetch_events() {
                    Ok(es) => es
                        .filter(|e| e.event_type() == EventType::KEY)
                        .filter_map(|e| {
                            self.aus
                                .lock()
                                .ok()
                                .map(|mut a| a.melden(e.code(), e.value(), ms))
                        })
                        .flatten()
                        .collect::<Vec<_>>(),
                    Err(_) => continue,
                };
                for e in ereignisse {
                    if self.ziel.send(e).is_ok() {
                        (self.wecken)();
                    }
                }
            }
        }
    }
}

/// Wartet auf die nächste Taste oder Maustaste (ab der mittleren) und meldet
/// sie; Esc meldet `None`. Links-/Rechtsklick wird ignoriert.
pub(super) struct Lauscher {
    stop: Arc<AtomicBool>,
    faden: Option<std::thread::JoinHandle<()>>,
}

impl Lauscher {
    pub(super) fn starten(
        ziel: Sender<Option<Taste>>,
        wecken: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let faden = std::thread::Builder::new()
            .name("evdev-lauscher".into())
            .spawn(move || lauschen(ziel, wecken, stop2))
            .ok()?;
        Some(Self {
            stop,
            faden: Some(faden),
        })
    }
}

impl Drop for Lauscher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(f) = self.faden.take() {
            let _ = f.join();
        }
    }
}

fn lauschen(
    ziel: Sender<Option<Taste>>,
    wecken: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
) {
    let mut geraete = geraete_oeffnen();
    for g in &geraete {
        nonblock(g.as_raw_fd());
    }
    while !stop.load(Ordering::SeqCst) {
        let mut fds: Vec<libc::pollfd> = geraete
            .iter()
            .map(|g| libc::pollfd {
                fd: g.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        if poll(&mut fds, 400) == 0 {
            continue;
        }
        for (i, g) in geraete.iter_mut().enumerate() {
            if fds[i].revents & libc::POLLIN == 0 {
                continue;
            }
            let Ok(es) = g.fetch_events() else {
                continue;
            };
            for e in es {
                if e.event_type() != EventType::KEY || e.value() != 1 {
                    continue;
                }
                let code = e.code();
                if code == BTN_LINKS || code == BTN_RECHTS {
                    continue; // Links-/Rechtsklick braucht man zum Klicken.
                }
                let taste = match code {
                    KEY_ESC => None,
                    BTN_MITTE => Some(Taste::Maus(2)),
                    BTN_SEITE => Some(Taste::Maus(3)),
                    BTN_EXTRA => Some(Taste::Maus(4)),
                    c if c < 0x100 => Some(Taste::aus_linux_code(c)),
                    _ => continue, // weitere Maustasten/Geräte interessieren nicht.
                };
                let _ = ziel.send(taste);
                wecken();
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tonfeder_domain::einstellungen::Taste as T;

    fn melden(taste: T, folge: &[(u16, i32)]) -> Vec<Ereignis> {
        let mut a = Auswerter::neu(taste).expect("Auswerter");
        folge
            .iter()
            .enumerate()
            .flat_map(|(i, &(code, wert))| a.melden(code, wert, i as u64))
            .collect()
    }

    #[test]
    fn taste_wird_auf_evdev_code_abgebildet() {
        assert_eq!(evdev_code(T::WahlLinks), Some(KEY_LEFTALT));
        assert_eq!(evdev_code(T::WahlRechts), Some(KEY_RIGHTALT));
        assert_eq!(evdev_code(T::BefehlRechts), Some(KEY_RIGHTCTRL));
        assert_eq!(evdev_code(T::Fn), Some(KEY_RIGHTMETA));
        assert_eq!(evdev_code(T::Tastatur(29)), Some(KEY_LEFTCTRL));
        assert_eq!(evdev_code(T::Maus(2)), Some(BTN_MITTE));
        assert_eq!(evdev_code(T::Maus(3)), Some(BTN_SEITE));
        assert_eq!(evdev_code(T::Maus(4)), Some(BTN_EXTRA));
        assert_eq!(evdev_code(T::Maus(0)), None);
    }

    #[test]
    fn modifikator_als_eigene_taste_runter_und_hoch() {
        let aus = melden(
            T::WahlLinks, // KEY_LEFTALT
            &[(KEY_LEFTALT, 1), (KEY_LEFTALT, 2), (KEY_LEFTALT, 0)],
        );
        assert_eq!(
            aus,
            vec![
                Ereignis::Taste {
                    unten: true,
                    andere: false,
                    ms: 0
                },
                // Die Wiederholung (wert = 2) meldet nichts Neues.
                Ereignis::Taste {
                    unten: false,
                    andere: false,
                    ms: 2
                },
            ]
        );
    }

    #[test]
    fn anderer_modifikator_waehrend_eigener_taste_ist_kuerzel() {
        // Eigene Taste ist ein Modifikator (Alt links); Strg währenddessen → Kürzel.
        let aus = melden(
            T::WahlLinks,
            &[
                (KEY_LEFTALT, 1),
                (KEY_LEFTCTRL, 1),
                (KEY_LEFTCTRL, 0),
                (KEY_LEFTALT, 0),
            ],
        );
        assert!(aus.contains(&Ereignis::Modifikator), "{aus:?}");
        // Eigene Taste ist KEINE Modifikatortaste (F9); Strg währenddessen → normaler Tastendruck.
        let aus = melden(
            T::Tastatur(88), // KEY_F12
            &[(88, 1), (KEY_LEFTCTRL, 1)],
        );
        assert!(
            aus.contains(&Ereignis::Tastendruck { escape: false }),
            "{aus:?}"
        );
    }

    #[test]
    fn bereits_unten_liegender_modifikator_macht_andere() {
        // Erst Strg drücken, dann die eigene Alt-Taste: „andere“ ist gesetzt,
        // die PTT-Maschine startet deshalb nicht (Kürzel).
        let aus = melden(T::WahlLinks, &[(KEY_LEFTCTRL, 1), (KEY_LEFTALT, 1)]);
        assert!(matches!(
            aus.last(),
            Some(Ereignis::Taste {
                unten: true,
                andere: true,
                ..
            })
        ));
    }

    #[test]
    fn esc_waehrend_halten_ist_escape() {
        let aus = melden(T::WahlLinks, &[(KEY_LEFTALT, 1), (KEY_ESC, 1)]);
        assert!(
            aus.contains(&Ereignis::Tastendruck { escape: true }),
            "{aus:?}"
        );
    }

    #[test]
    fn unten_braucht_wiederholung_nur_bei_tastatur() {
        let mut a = Auswerter::neu(T::WahlLinks).unwrap();
        a.melden(KEY_LEFTALT, 1, 0);
        assert!(a.unten(1_500));
        a.melden(KEY_LEFTALT, 2, 1_500); // Wiederholung hält den Wächter am Leben.
        assert!(a.unten(3_000));
        a.melden(KEY_LEFTALT, 0, 4_000);
        assert!(!a.unten(4_100));

        // Maustasten brauchen keine Wiederholung.
        let mut m = Auswerter::neu(T::Maus(2)).unwrap();
        m.melden(BTN_MITTE, 1, 0);
        assert!(m.unten(10_000));
    }
}
