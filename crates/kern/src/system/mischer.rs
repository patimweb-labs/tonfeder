//! Mischt mehrere Systemton-Quellen (je 16 kHz mono, jede mit eigenem
//! Zeitanker) zu einer Spur — unter Windows eine Quelle je Ausgabegerät, damit
//! der Mitschnitt wie auf dem Mac alles hört, egal über welches Gerät eine App
//! (etwa Teams über das Headset) ausgibt.
//!
//! Rein und ohne Geräte: die Plattform liefert Proben mit Anker, der Mischer
//! legt sie über die Anker auf eine gemeinsame Zeitachse und summiert.

#![cfg_attr(target_os = "macos", allow(dead_code))]

use std::collections::VecDeque;
use std::time::Instant;

/// So weit (Proben, 16 kHz) darf eine Quelle hinter der schnellsten
/// zurückliegen, bevor der Mischer nicht mehr auf sie wartet (Gerät hängt
/// oder wurde abgezogen, ohne Fehler zu melden). 500 ms.
const WARTEN_MAX: usize = 8_000;

#[derive(Default)]
struct Quelle {
    /// Index der vorderen Probe auf der gemeinsamen Achse; `None` bis zum
    /// ersten Anker.
    naechster: Option<usize>,
    puffer: VecDeque<f32>,
    aus: bool,
}

impl Quelle {
    fn ende(&self) -> Option<usize> {
        self.naechster.map(|n| n + self.puffer.len())
    }
}

pub(crate) struct Mischer {
    rate: f64,
    /// Zeitpunkt der gemeinsamen Probe 0 (Anker der ersten Quelle).
    t0: Option<Instant>,
    quellen: Vec<Quelle>,
    /// So viele Proben sind schon ausgegeben.
    ausgegeben: usize,
}

impl Mischer {
    pub fn neu(quellen: usize, rate: u32) -> Mischer {
        Mischer {
            rate: rate as f64,
            t0: None,
            quellen: (0..quellen).map(|_| Quelle::default()).collect(),
            ausgegeben: 0,
        }
    }

    /// Anker der gemeinsamen Probe 0; `None`, solange keine Quelle lief.
    pub fn start(&self) -> Option<Instant> {
        self.t0
    }

    /// Neue Proben der Quelle `i`; `start` ist der Anker ihrer Probe 0.
    pub fn zufuegen(&mut self, i: usize, start: Instant, proben: &[f32]) {
        let rate = self.rate;
        let t0 = *self.t0.get_or_insert(start);
        let ausgegeben = self.ausgegeben;
        let Some(q) = self.quellen.get_mut(i) else {
            return;
        };
        if q.aus {
            return;
        }
        let mut proben = proben;
        if q.naechster.is_none() {
            // Versatz der Quelle auf der gemeinsamen Achse (darf vor t0 liegen).
            let versatz = match start.checked_duration_since(t0) {
                Some(d) => (d.as_secs_f64() * rate).round() as i64,
                None => -((t0.duration_since(start).as_secs_f64() * rate).round() as i64),
            };
            // Was vor der Achse oder vor dem schon Ausgegebenen liegt, fällt weg.
            let erster = versatz.max(ausgegeben as i64);
            let weg = (erster - versatz) as usize;
            proben = proben.get(weg..).unwrap_or(&[]);
            q.naechster = Some(erster as usize);
        } else if q.ende().is_some_and(|e| e + WARTEN_MAX < ausgegeben) {
            // Die Quelle stand still (Gerät lieferte nichts) und liefert
            // wieder: ab jetzt einreihen statt ihre frischen Proben als
            // veraltet zu verwerfen.
            q.puffer.clear();
            q.naechster = Some(ausgegeben);
        }
        q.puffer.extend(proben.iter().copied());
    }

    /// Quelle `i` liefert nicht mehr (Fehler, Gerät weg).
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn quelle_aus(&mut self, i: usize) {
        if let Some(q) = self.quellen.get_mut(i) {
            q.aus = true;
        }
    }

    /// Gibt alles zurück, was jetzt fertig gemischt werden kann: bis zu der
    /// Stelle, die alle laufenden Quellen erreicht haben. Eine Quelle, die
    /// mehr als [`WARTEN_MAX`] zurückliegt, hält nicht auf (ihr Fehlen zählt
    /// als Stille).
    pub fn mischen(&mut self) -> Vec<f32> {
        self.bis(false)
    }

    /// Wie [`Mischer::mischen`], aber ohne zu warten: alles bis zur weitesten
    /// Quelle (beim Beenden).
    pub fn abschliessen(&mut self) -> Vec<f32> {
        self.bis(true)
    }

    fn bis(&mut self, alles: bool) -> Vec<f32> {
        let enden: Vec<usize> = self
            .quellen
            .iter()
            .filter(|q| !q.aus || !q.puffer.is_empty())
            .filter_map(Quelle::ende)
            .collect();
        let Some(&weitest) = enden.iter().max() else {
            return Vec::new();
        };
        let ziel = if alles {
            weitest
        } else {
            self.quellen
                .iter()
                .filter(|q| !q.aus)
                .filter_map(Quelle::ende)
                .filter(|&e| e + WARTEN_MAX >= weitest)
                .min()
                .unwrap_or(weitest)
        };
        if ziel <= self.ausgegeben {
            return Vec::new();
        }
        let mut aus = vec![0.0f32; ziel - self.ausgegeben];
        let basis = self.ausgegeben;
        for q in self
            .quellen
            .iter_mut()
            .filter(|q| !q.aus || !q.puffer.is_empty())
        {
            let Some(n) = q.naechster else { continue };
            // Proben vor `basis` (Quelle lag zu weit zurück) verfallen.
            let mut n = n;
            while n < basis && q.puffer.pop_front().is_some() {
                n += 1;
            }
            n = n.max(basis);
            while n < ziel {
                let Some(v) = q.puffer.pop_front() else { break };
                aus[n - basis] += v;
                n += 1;
            }
            q.naechster = Some(n);
        }
        for v in &mut aus {
            *v = v.clamp(-1.0, 1.0);
        }
        self.ausgegeben = ziel;
        aus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const RATE: u32 = 16_000;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn eine_quelle_geht_unveraendert_durch() {
        let t = Instant::now();
        let mut m = Mischer::neu(1, RATE);
        m.zufuegen(0, t, &[0.1, 0.2, 0.3]);
        assert_eq!(m.mischen(), vec![0.1, 0.2, 0.3]);
        m.zufuegen(0, t, &[0.4]);
        assert_eq!(m.mischen(), vec![0.4]);
        assert_eq!(m.start(), Some(t));
    }

    #[test]
    fn zwei_quellen_werden_nach_anker_summiert() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        // Quelle 1 startet 1 ms (16 Proben) später.
        m.zufuegen(0, t, &[0.1; 32]);
        m.zufuegen(1, t + ms(1), &[0.2; 16]);
        let aus = m.mischen();
        assert_eq!(aus.len(), 32);
        assert!(aus[..16].iter().all(|&v| (v - 0.1).abs() < 1e-6));
        assert!(aus[16..].iter().all(|&v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn wartet_auf_die_langsamere_quelle() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(0, t, &[0.1; 100]);
        m.zufuegen(1, t, &[0.1; 40]);
        assert_eq!(m.mischen().len(), 40);
        m.zufuegen(1, t, &[0.1; 60]);
        assert_eq!(m.mischen().len(), 60);
    }

    #[test]
    fn haengende_quelle_haelt_nicht_ewig_auf() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(1, t, &[0.0; 10]);
        m.zufuegen(0, t, &vec![0.1; 20_000]);
        // Quelle 1 liegt > 500 ms zurück: es wird ohne sie gemischt.
        let aus = m.mischen();
        assert_eq!(aus.len(), 20_000);
        // Kommt sie wieder, wird sie ab jetzt eingereiht und gemischt.
        m.zufuegen(1, t, &[0.5; 10]);
        m.zufuegen(0, t, &[0.1; 10]);
        let aus = m.mischen();
        assert_eq!(aus.len(), 10);
        assert!(aus.iter().all(|&v| (v - 0.6).abs() < 1e-6));
    }

    #[test]
    fn quelle_ohne_anker_haelt_nicht_auf() {
        let t = Instant::now();
        let mut m = Mischer::neu(3, RATE);
        m.zufuegen(0, t, &[0.1; 50]);
        // Quellen 1 und 2 liefern nie (Gerät spielt nichts, keine Stille möglich).
        assert_eq!(m.mischen().len(), 50);
    }

    #[test]
    fn spaete_quelle_verliert_nur_das_schon_ausgegebene() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(0, t, &[0.1; 160]);
        assert_eq!(m.mischen().len(), 160);
        // Quelle 1 meldet sich spät, ihr Anker liegt aber bei t: die ersten
        // 160 Proben sind schon vorbei und fallen weg.
        m.zufuegen(1, t, &[0.2; 200]);
        m.zufuegen(0, t, &[0.1; 40]);
        let aus = m.mischen();
        assert_eq!(aus.len(), 40);
        assert!(aus.iter().all(|&v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn ausgefallene_quelle_haelt_nicht_auf() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(0, t, &[0.1; 100]);
        m.zufuegen(1, t, &[0.1; 10]);
        m.quelle_aus(1);
        assert_eq!(m.mischen().len(), 100);
    }

    #[test]
    fn ausfall_behaelt_bereits_gelieferten_ton() {
        let mut m = Mischer::neu(1, RATE);
        m.zufuegen(0, Instant::now(), &[0.4; 100]);
        m.quelle_aus(0);
        assert_eq!(m.mischen(), vec![0.4; 100]);
        assert!(m.abschliessen().is_empty());
    }
    #[test]
    fn abschliessen_gibt_alles_aus() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(0, t, &[0.1; 100]);
        m.zufuegen(1, t, &[0.1; 30]);
        assert_eq!(m.mischen().len(), 30);
        let rest = m.abschliessen();
        assert_eq!(rest.len(), 70);
        assert!(rest.iter().all(|&v| (v - 0.1).abs() < 1e-6));
    }

    #[test]
    fn summe_wird_begrenzt() {
        let t = Instant::now();
        let mut m = Mischer::neu(2, RATE);
        m.zufuegen(0, t, &[0.8; 4]);
        m.zufuegen(1, t, &[0.8; 4]);
        assert!(m.mischen().iter().all(|&v| v <= 1.0));
    }
}
