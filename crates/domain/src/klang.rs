//! Die Hinweisklänge bei Start und Ende einer Aufnahme — als Rechnung, nicht
//! als Datei. So klingen sie auf jedem System gleich (statt „Tink“, Windows-
//! Klangschema oder freedesktop-Thema) und brauchen keine Ressourcen.
//!
//! Zwei kurze, leise Sinustöne mit weichem Einsatz und schnellem Ausklingen:
//! aufwärts beim Start, abwärts beim Ende. Kein Klick am Anfang und Ende,
//! keine Obertöne, die schrill werden könnten.

use std::f32::consts::TAU;

/// Welcher Hinweis gespielt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hinweis {
    /// Die Aufnahme läuft (aufsteigend).
    Start,
    /// Die Aufnahme ist beendet (absteigend).
    Ende,
}

/// Spitzenpegel des ganzen Klangs (linear, 1.0 = Vollaussteuerung; ≈ −20 dBFS).
pub const LAUTSTAERKE: f32 = 0.1;

/// Tonhöhen in Hz: eine Quarte, E5 und A5 — hell, aber nicht spitz.
const TIEF: f32 = 659.25;
const HOCH: f32 = 880.0;

/// Der zweite Ton setzt so viele Millisekunden nach dem ersten ein.
const VERSATZ_MS: f32 = 75.0;
/// Länge eines Tons.
const TON_MS: f32 = 150.0;
/// Weicher Einsatz (kein Klick).
const EINSATZ_MS: f32 = 8.0;
/// Zeitkonstante des Ausklingens.
const ABKLINGEN_MS: f32 = 40.0;
/// Am Ende eines Tons wird auf null ausgeblendet (kein Klick).
const AUSBLENDEN_MS: f32 = 20.0;

/// Gesamtlänge eines Hinweises in Millisekunden.
pub const LAENGE_MS: f32 = VERSATZ_MS + TON_MS;

/// Die Proben des Hinweises, mono, bei `rate` Hz.
pub fn proben(hinweis: Hinweis, rate: u32) -> Vec<f32> {
    let rate = rate.max(1) as f32;
    let (erster, zweiter) = match hinweis {
        Hinweis::Start => (TIEF, HOCH),
        Hinweis::Ende => (HOCH, TIEF),
    };
    let n = (LAENGE_MS / 1000.0 * rate).ceil() as usize;
    let versatz = VERSATZ_MS / 1000.0;
    // Der erste Ton ist beim Einsatz des zweiten schon abgeklungen; der zweite
    // etwas leiser, damit der Klang nach hinten nicht anschwillt.
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            LAUTSTAERKE * (ton(t, erster) + 0.8 * ton(t - versatz, zweiter))
        })
        .collect()
}

/// Ein einzelner Ton zur Zeit `t` (Sekunden seit seinem Einsatz), Spitze 1.
fn ton(t: f32, frequenz: f32) -> f32 {
    let ms = t * 1000.0;
    if !(0.0..TON_MS).contains(&ms) {
        return 0.0;
    }
    let einsatz = (ms / EINSATZ_MS).min(1.0);
    // Halbe Kosinuswelle statt Gerade: rund ohne Knick.
    let einsatz = 0.5 - 0.5 * (einsatz * std::f32::consts::PI).cos();
    let abklingen = (-(ms - EINSATZ_MS).max(0.0) / ABKLINGEN_MS).exp();
    let ende = ((TON_MS - ms) / AUSBLENDEN_MS).min(1.0);
    einsatz * abklingen * ende * (TAU * frequenz * t).sin()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn spitze(p: &[f32]) -> f32 {
        p.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// Nulldurchgänge je Sekunde ≈ doppelte Frequenz.
    fn frequenz(p: &[f32], rate: u32) -> f32 {
        let wechsel = p
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        wechsel as f32 * rate as f32 / p.len() as f32 / 2.0
    }

    #[test]
    fn leise_und_kurz() {
        for h in [Hinweis::Start, Hinweis::Ende] {
            let p = proben(h, RATE);
            assert!(spitze(&p) <= LAUTSTAERKE, "{h:?}: {}", spitze(&p));
            assert!(spitze(&p) > LAUTSTAERKE * 0.5, "{h:?} zu leise");
            assert!(p.len() as f32 / RATE as f32 <= 0.25);
        }
    }

    #[test]
    fn ohne_klick_an_den_raendern() {
        for h in [Hinweis::Start, Hinweis::Ende] {
            let p = proben(h, RATE);
            let rand = RATE as usize / 1000; // 1 ms
            assert!(spitze(&p[..rand]) < 0.05 * LAUTSTAERKE, "{h:?} Anfang");
            assert!(
                spitze(&p[p.len() - rand..]) < 0.05 * LAUTSTAERKE,
                "{h:?} Ende"
            );
        }
    }

    #[test]
    fn start_steigt_ende_faellt() {
        let mitte = (VERSATZ_MS / 1000.0 * RATE as f32) as usize;
        let start = proben(Hinweis::Start, RATE);
        let ende = proben(Hinweis::Ende, RATE);
        let s = (
            frequenz(&start[..mitte], RATE),
            frequenz(&start[mitte..], RATE),
        );
        let e = (
            frequenz(&ende[..mitte], RATE),
            frequenz(&ende[mitte..], RATE),
        );
        assert!(s.0 < s.1, "Start {s:?}");
        assert!(e.0 > e.1, "Ende {e:?}");
    }

    #[test]
    fn gleich_bei_jeder_rate() {
        for rate in [16_000, 44_100, 48_000, 96_000] {
            let p = proben(Hinweis::Start, rate);
            let soll = (LAENGE_MS / 1000.0 * rate as f32).ceil() as usize;
            assert_eq!(p.len(), soll);
            assert!(spitze(&p) <= LAUTSTAERKE);
        }
        assert!(proben(Hinweis::Ende, 0).len() <= 1);
    }
}
