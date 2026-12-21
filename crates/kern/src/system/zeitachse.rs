//! Hält den Systemton auf der Zeitachse des Mikrofons (Windows).
//!
//! Der Echo-Filter paart Mikrofon und Systemton nach Probennummer. Das stimmt
//! nur, solange beide Zählungen gleich schnell laufen wie die Uhr. Der
//! WASAPI-Loopback tut das nicht von allein: bei Aussetzern fehlen Pakete, ohne
//! Wiedergabe kommt gar nichts, und jedes Gerät hat seinen eigenen Takt. Fehlt
//! etwas, rutscht die Referenz hinter das Echo, und die Boxen landen in der
//! Mikrofonspur.
//!
//! [`Gleichlauf`] füllt Lücken je Gerät anhand der Aufnahmezeit, der
//! [`Zeitmischer`] legt alle Geräte auf eine gemeinsame, lückenlose Achse.
//! Rein und ohne Geräte, damit es auf jedem System getestet werden kann.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Ab so viel Abweichung von der Uhr wird ausgeglichen. Darunter liegt das
/// normale Zittern der Zeitstempel.
const TOLERANZ: Duration = Duration::from_millis(30);

/// Längere Lücken werden nicht aufgefüllt, sondern neu verankert (Rechner
/// schlief, lange nichts gespielt).
const LUECKE_MAX: Duration = Duration::from_secs(10);

/// So weit darf die gemischte Spur hinter der Uhr liegen. Was ein Gerät bis
/// dahin nicht geliefert hat, zählt als Stille.
const NACHLAUF_MAX: Duration = Duration::from_millis(500);

/// Was vor dem nächsten Paket zu tun ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ausgleich {
    Keiner,
    /// So viele Rahmen fehlen: vorher Stille einfügen.
    Stille(usize),
    /// So viele Rahmen sind zu viel: vorn im Paket weglassen.
    Weg(usize),
    /// Zu große Lücke: mit diesem Paket beginnt die Zählung neu.
    Neu,
}

/// Vergleicht die Rahmenzahl eines Geräts mit der Uhr.
pub(crate) struct Gleichlauf {
    rate: f64,
    /// Aufnahmezeit (Geräteuhr) und Wanduhr des ersten Rahmens.
    anker: Option<(Duration, Instant)>,
    rahmen: u64,
}

impl Gleichlauf {
    pub fn neu(rate: u32) -> Gleichlauf {
        Gleichlauf {
            rate: f64::from(rate.max(1)),
            anker: None,
            rahmen: 0,
        }
    }

    /// Wanduhrzeit des ersten Rahmens.
    pub fn start(&self) -> Option<Instant> {
        self.anker.map(|a| a.1)
    }

    /// Ein Paket mit `n` Rahmen, aufgenommen ab `aufnahme`, kam um `jetzt` an.
    ///
    /// Ausgeglichen wird nur, wenn Aufnahmezeit und Wanduhr dasselbe sagen, und
    /// dann um den kleineren Betrag: ein verspäteter Aufruf oder ein kaputter
    /// Zeitstempel allein ändert nichts.
    pub fn paket(&mut self, aufnahme: Duration, jetzt: Instant, n: usize) -> Ausgleich {
        let erster = jetzt
            .checked_sub(Duration::from_secs_f64(n as f64 / self.rate))
            .unwrap_or(jetzt);
        let Some((geraet0, wand0)) = self.anker else {
            self.anker = Some((aufnahme, erster));
            self.rahmen = n as u64;
            return Ausgleich::Keiner;
        };
        let ist = self.rahmen as f64;
        let geraet = (aufnahme.as_secs_f64() - geraet0.as_secs_f64()) * self.rate - ist;
        let wand = sekunden(wand0, erster) * self.rate - ist;
        let abweichung = if geraet * wand <= 0.0 {
            0.0
        } else if geraet.abs() < wand.abs() {
            geraet
        } else {
            wand
        };
        let ausgleich = if abweichung.abs() <= TOLERANZ.as_secs_f64() * self.rate {
            Ausgleich::Keiner
        } else if abweichung > LUECKE_MAX.as_secs_f64() * self.rate {
            Ausgleich::Neu
        } else if abweichung > 0.0 {
            Ausgleich::Stille(abweichung.round() as usize)
        } else {
            Ausgleich::Weg((-abweichung).round().min(n as f64) as usize)
        };
        match ausgleich {
            Ausgleich::Keiner => self.rahmen += n as u64,
            Ausgleich::Stille(s) => self.rahmen += (s + n) as u64,
            Ausgleich::Weg(w) => self.rahmen += (n - w) as u64,
            Ausgleich::Neu => {
                self.anker = Some((aufnahme, erster));
                self.rahmen = n as u64;
            }
        }
        ausgleich
    }
}

/// Sekunden von `von` bis `bis`, auch negativ.
fn sekunden(von: Instant, bis: Instant) -> f64 {
    match bis.checked_duration_since(von) {
        Some(d) => d.as_secs_f64(),
        None => -von.duration_since(bis).as_secs_f64(),
    }
}

struct Quelle {
    /// Platz der vorderen Probe auf der gemeinsamen Achse.
    vorn: i64,
    puffer: VecDeque<f32>,
}

/// Mischt Geräte, die kommen und gehen dürfen, zu einer Spur, die nie
/// stehen bleibt: ohne Ton läuft sie als Stille weiter.
pub(crate) struct Zeitmischer {
    rate: f64,
    t0: Instant,
    quellen: HashMap<usize, Quelle>,
    naechste: usize,
    ausgegeben: i64,
}

impl Zeitmischer {
    /// Probe 0 der gemischten Spur liegt bei `t0`.
    pub fn neu(t0: Instant, rate: u32) -> Zeitmischer {
        Zeitmischer {
            rate: f64::from(rate),
            t0,
            quellen: HashMap::new(),
            naechste: 0,
            ausgegeben: 0,
        }
    }

    fn platz(&self, t: Instant) -> i64 {
        (sekunden(self.t0, t) * self.rate).round() as i64
    }

    /// Nimmt eine Quelle auf, deren Probe 0 bei `start` liegt.
    pub fn aufnehmen(&mut self, start: Instant) -> usize {
        let id = self.naechste;
        self.naechste += 1;
        let vorn = self.platz(start);
        self.quellen.insert(
            id,
            Quelle {
                vorn,
                puffer: VecDeque::new(),
            },
        );
        id
    }

    pub fn zufuegen(&mut self, id: usize, proben: &[f32]) {
        if let Some(q) = self.quellen.get_mut(&id) {
            q.puffer.extend(proben);
        }
    }

    pub fn entfernen(&mut self, id: usize) {
        self.quellen.remove(&id);
    }

    /// Alles, was um `jetzt` fertig ist: so weit, wie jede Quelle geliefert
    /// hat, mindestens aber bis [`NACHLAUF_MAX`] hinter die Uhr.
    pub fn mischen(&mut self, jetzt: Instant) -> Vec<f32> {
        let boden = self.platz(jetzt) - (NACHLAUF_MAX.as_secs_f64() * self.rate) as i64;
        let bis = self.enden().min().map_or(boden, |e| e.max(boden));
        self.ausgeben(bis)
    }

    /// Beim Beenden: alles bis zur weitesten Quelle.
    pub fn abschliessen(&mut self) -> Vec<f32> {
        let bis = self.enden().max().unwrap_or(self.ausgegeben);
        self.ausgeben(bis)
    }

    fn enden(&self) -> impl Iterator<Item = i64> + '_ {
        self.quellen
            .values()
            .map(|q| q.vorn + q.puffer.len() as i64)
    }

    fn ausgeben(&mut self, bis: i64) -> Vec<f32> {
        let von = self.ausgegeben;
        if bis <= von {
            return Vec::new();
        }
        let mut aus = vec![0.0f32; (bis - von) as usize];
        for q in self.quellen.values_mut() {
            // Was vor `von` liegt, kam zu spät und fällt weg.
            let spaet = (von - q.vorn).clamp(0, q.puffer.len() as i64);
            q.puffer.drain(..spaet as usize);
            q.vorn += spaet;
            let n = (bis - q.vorn).clamp(0, q.puffer.len() as i64);
            if n == 0 {
                continue;
            }
            let ab = (q.vorn - von) as usize;
            for (ziel, v) in aus[ab..].iter_mut().zip(q.puffer.drain(..n as usize)) {
                *ziel += v;
            }
            q.vorn += n;
        }
        for v in &mut aus {
            *v = v.clamp(-1.0, 1.0);
        }
        self.ausgegeben = bis;
        aus
    }
}

/// Wann ein Gerät, das sich nicht öffnen ließ oder ausfiel, wieder an der Reihe
/// ist: erst nach 1 s, dann immer seltener, höchstens alle 30 s.
#[derive(Default)]
pub(crate) struct Wiederversuche {
    geraete: HashMap<String, (u32, Instant)>,
}

impl Wiederversuche {
    pub fn faellig(&self, id: &str, jetzt: Instant) -> bool {
        self.geraete.get(id).is_none_or(|&(_, ab)| jetzt >= ab)
    }

    pub fn gescheitert(&mut self, id: &str, jetzt: Instant) {
        let n = self.geraete.get(id).map_or(0, |e| e.0);
        let pause = Duration::from_secs((1u64 << n.min(5)).min(30));
        self.geraete.insert(id.into(), (n + 1, jetzt + pause));
    }

    /// Das Gerät liefert: der nächste Ausfall beginnt wieder bei 1 s.
    pub fn gelungen(&mut self, id: &str) {
        self.geraete.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Paket von 10 ms, aufgenommen bei `bei`, pünktlich angekommen.
    fn paket(g: &mut Gleichlauf, t: Instant, bei: u64) -> Ausgleich {
        g.paket(ms(5_000 + bei), t + ms(bei + 10), 160)
    }

    #[test]
    fn gleichlauf_fuellt_fehlende_pakete() {
        let t = Instant::now();
        let mut g = Gleichlauf::neu(RATE);
        assert_eq!(paket(&mut g, t, 0), Ausgleich::Keiner);
        assert_eq!(g.start(), Some(t));
        assert_eq!(paket(&mut g, t, 10), Ausgleich::Keiner);
        // 20…120 ms fehlen.
        assert_eq!(paket(&mut g, t, 120), Ausgleich::Stille(1_600));
        assert_eq!(paket(&mut g, t, 130), Ausgleich::Keiner);
    }

    #[test]
    fn gleichlauf_laesst_verspaetete_aufrufe_und_kaputte_stempel_in_ruhe() {
        let t = Instant::now();
        let mut g = Gleichlauf::neu(RATE);
        paket(&mut g, t, 0);
        // Aufruf 200 ms zu spät, aufgenommen aber lückenlos.
        assert_eq!(g.paket(ms(5_010), t + ms(220), 160), Ausgleich::Keiner);
        // Zeitstempel springt, die Wanduhr nicht.
        assert_eq!(g.paket(ms(900_000), t + ms(30), 160), Ausgleich::Keiner);
        assert_eq!(g.paket(Duration::ZERO, t + ms(40), 160), Ausgleich::Keiner);
    }

    #[test]
    fn gleichlauf_kuerzt_ein_zu_schnelles_geraet() {
        let t = Instant::now();
        let mut g = Gleichlauf::neu(RATE);
        // Je Paket 165 statt 160 Rahmen: läuft der Uhr davon.
        let mut behalten = 0usize;
        for i in 0..100u64 {
            let weg = match g.paket(ms(i * 10), t + ms(i * 10 + 10), 165) {
                Ausgleich::Weg(w) => w,
                a => {
                    assert_eq!(a, Ausgleich::Keiner);
                    0
                }
            };
            behalten += 165 - weg;
        }
        assert!(behalten.abs_diff(16_000) <= 700, "{behalten}");
    }

    #[test]
    fn gleichlauf_verankert_nach_langer_luecke_neu() {
        let t = Instant::now();
        let mut g = Gleichlauf::neu(RATE);
        paket(&mut g, t, 0);
        assert_eq!(paket(&mut g, t, 3_600_000), Ausgleich::Neu);
        assert_eq!(g.start(), Some(t + ms(3_600_000)));
        assert_eq!(paket(&mut g, t, 3_600_010), Ausgleich::Keiner);
    }

    #[test]
    fn mischer_summiert_nach_zeit_und_begrenzt() {
        let t = Instant::now();
        let mut m = Zeitmischer::neu(t, RATE);
        let a = m.aufnehmen(t);
        let b = m.aufnehmen(t + ms(1));
        m.zufuegen(a, &[0.6; 32]);
        m.zufuegen(b, &[0.7; 16]);
        let aus = m.mischen(t + ms(2));
        assert_eq!(aus.len(), 32);
        assert!(aus[..16].iter().all(|&v| v == 0.6));
        assert!(aus[16..].iter().all(|&v| v == 1.0));
    }

    #[test]
    fn mischer_laeuft_ohne_quellen_als_stille_weiter() {
        let t = Instant::now();
        let mut m = Zeitmischer::neu(t, RATE);
        assert!(m.mischen(t + ms(400)).is_empty());
        assert_eq!(m.mischen(t + ms(1_500)), vec![0.0; 16_000]);
        // Ein Gerät kommt erst jetzt dazu und landet an der richtigen Stelle.
        let a = m.aufnehmen(t + ms(1_600));
        m.zufuegen(a, &[0.5; 160]);
        let aus = m.mischen(t + ms(1_610));
        assert_eq!(aus.len(), 9_760);
        assert!(aus[..9_600].iter().all(|&v| v == 0.0));
        assert!(aus[9_600..].iter().all(|&v| v == 0.5));
    }

    #[test]
    fn mischer_wartet_kurz_und_verliert_die_zeit_nicht() {
        let t = Instant::now();
        let mut m = Zeitmischer::neu(t, RATE);
        let a = m.aufnehmen(t);
        let b = m.aufnehmen(t);
        m.zufuegen(a, &[0.1; 16_000]);
        m.zufuegen(b, &[0.1; 160]);
        // b hängt: gemischt wird bis 500 ms hinter die Uhr.
        assert_eq!(m.mischen(t + ms(1_000)).len(), 8_000);
        // b holt alles nach; das Verpasste fällt weg, der Rest sitzt richtig.
        m.zufuegen(b, &[0.9; 7_840]);
        m.zufuegen(b, &[0.2; 8_000]);
        let aus = m.mischen(t + ms(1_000));
        assert_eq!(aus.len(), 8_000);
        assert!(aus.iter().all(|&v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn mischer_ohne_entfernte_quelle_und_mit_rest() {
        let t = Instant::now();
        let mut m = Zeitmischer::neu(t, RATE);
        let a = m.aufnehmen(t);
        let b = m.aufnehmen(t);
        m.zufuegen(a, &[0.1; 100]);
        m.zufuegen(b, &[0.1; 10]);
        assert_eq!(m.mischen(t).len(), 10);
        m.entfernen(b);
        assert_eq!(m.mischen(t).len(), 90);
        m.zufuegen(a, &[0.1; 5]);
        assert_eq!(m.abschliessen().len(), 5);
    }

    #[test]
    fn wiederversuche_werden_seltener() {
        let t = Instant::now();
        let mut w = Wiederversuche::default();
        assert!(w.faellig("a", t));
        w.gescheitert("a", t);
        assert!(!w.faellig("a", t));
        assert!(w.faellig("a", t + ms(1_000)));
        for _ in 0..40 {
            w.gescheitert("a", t);
        }
        assert!(!w.faellig("a", t + ms(29_000)));
        assert!(w.faellig("a", t + ms(30_000)));
        w.gelungen("a");
        assert!(w.faellig("a", t));
    }
}
