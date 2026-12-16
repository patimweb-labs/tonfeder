//! Echounterdrückung (AEC): rechnet den Systemton aus dem Mikrofon heraus,
//! der über die Boxen zurück ins Mikrofon kommt.
//!
//! Verfahren und Aufbau sind übernommen und angepasst aus dem eigenen Projekt
//! **Crosspoint** (`crates/core/src/aec.rs`, gleiche Lizenz, MIT). Dort läuft
//! der Filter bei 48 kHz in einem Mischer; hier arbeitet er direkt bei 16 kHz
//! mono — der Abtastrate, die die Spracherkennung erwartet. Der Rechner ist
//! [`sonora`], die Übersetzung von WebRTCs `AudioProcessing` nach Rust
//! (BSD-3, reines Rust, keine C-Bibliothek) — dasselbe Verfahren wie PipeWires
//! `module-echo-cancel`.
//!
//! AEC3 rechnet in Rahmen von 10 ms (160 Samples bei 16 kHz). Der
//! [`Echounterdruecker`] sammelt Samples ein und gibt sie einen Rahmen später
//! aus. Mikrofon und Systemton sind zwei getrennte Ströme mit eigenen Uhren:
//! bei gleicher Probennummer liegt das Echo vor der Referenz (live gemessen
//! 44 bzw. 88 ms). Deshalb wird das Mikrofon nach Probennummer mit festem
//! Vorlauf gepaart (`mic[k]` bekommt `ref[k + VORLAUF]`, 200 ms). Startet der
//! Systemton dazu zeitlich verschoben (ein Bluetooth-Mikrofon kommt oft 0,3–2 s
//! später), verankert [`Echounterdruecker::verankern`] beide Ströme an ihrer
//! Probe 0: gepaart wird dann `ref[k + ref_minus_mic + VORLAUF]`. Spielt nichts
//! (Referenz still), kommt das Mikrofon unverändert durch, nur verzögert.

use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

/// Länge eines Rahmens, den AEC3 verarbeitet: 10 ms bei 16 kHz.
const RAHMEN: usize = 160;
/// Was AEC3 selbst an Verzögerung mitbringt (~9 ms bei 16 kHz). Zusammen mit
/// dem Sammler ergibt sich die Ausgabeverzögerung der Brücke.
const AEC3_VERZOEGERUNG: usize = 144;
/// Länge der Brücke (Mikrofon unverändert, nur verzögert).
const BRUECKE_MAX: usize = RAHMEN + AEC3_VERZOEGERUNG;

/// Unter diesem Pegel (Spitze im Rahmen, −80 dBFS) gilt die Referenz als still.
const STILL_SCHWELLE: f32 = 1.0e-4;
/// So viele stille Rahmen am Stück, bis durchgeschaltet wird.
const STILL_RAHMEN: u32 = 20;

/// Fester Vorlauf der Referenz gegen das Mikrofon: `mic[k]` wird mit
/// `ref[k + VORLAUF]` verarbeitet. Live gemessen (Sprache über Lautsprecher,
/// Mikrofon Sennheiser) liegt das Echo bei gleicher Probennummer 44 bzw. 88 ms
/// VOR der Referenz — zwei getrennte Ströme (cpal-Mikrofon, Systemton-Tap).
/// AEC3 kann nur Echo herausrechnen, das NACH der Referenz kommt; offline an
/// denselben echten Daten ergab ein Vorziehen der Referenz um N ms:
/// N=0 → 5,4 dB · 50 → 8,2 · 100 → 21,9 · 150 → 22,0 · 200 → 22,0 · 300 →
/// 21,4 dB Senkung (ab Sekunde 2). 200 ms liegen auf dem Plateau und lassen
/// zugleich Luft für die Schwankung 44 ↔ 88 ms.
pub const VORLAUF: usize = 16_000 / 5;

/// So lange darf das Mikrofon höchstens auf seine Referenz warten (1 s), bevor
/// die ältesten Proben mit Referenz 0 verarbeitet werden. Muss über
/// [`VORLAUF`] (200 ms) plus dem längsten Nachlauf der Systemton-Mischer
/// (500 ms) liegen: sonst geht das Mikrofon ungefiltert durch, obwohl die
/// Referenz nur etwas später kommt.
const WARTEN_MAX: usize = 16_000;

/// Echounterdrücker für 16-kHz-Mono.
pub struct Echounterdruecker {
    apm: AudioProcessing,
    /// Sammler für das, was die Boxen spielen (Referenz).
    referenz: [f32; RAHMEN],
    referenz_pos: usize,
    /// Sammler für das Mikrofon.
    mikro: [f32; RAHMEN],
    mikro_pos: usize,
    /// Ergebnis des letzten Rahmens; wird Sample für Sample ausgegeben.
    aus: [f32; RAHMEN],
    aus_pos: usize,
    /// Arbeitspuffer für sonora (die Render-Ausgabe wird nicht gebraucht).
    scratch: [f32; RAHMEN],
    /// Brücke: das Mikrofon unverändert, nur verzögert.
    bruecke: [f32; BRUECKE_MAX],
    bruecke_pos: usize,
    /// So viele Rahmen war die Referenz am Stück still.
    still_seit: u32,
    /// Gepufferte Referenzproben; `ref_basis` ist die absolute Nummer von
    /// `ref_puffer[0]`. Proben mit Nummern, die schon vorbei sind, fallen vorn
    /// heraus.
    ref_puffer: std::collections::VecDeque<f32>,
    ref_basis: u64,
    /// Absolute Nummer der nächsten Mikrofonprobe (wie viele schon verarbeitet).
    mic_konsumiert: u64,
    /// Mikrofonproben, die noch auf ihre Referenz warten.
    mikro_warte: std::collections::VecDeque<f32>,
    /// Versatz der Referenz-Probe 0 gegen die Mikrofon-Probe 0 in
    /// 16-kHz-Proben (positiv: der Systemton startete früher). `None`: noch
    /// nicht verankert — dann zählt nur der feste [`VORLAUF`].
    ref_minus_mic: Option<i64>,
}

impl Echounterdruecker {
    /// Legt den Rechner an (allokiert) — außerhalb des Audio-Threads aufrufen.
    pub fn neu(abtastrate: u32) -> Echounterdruecker {
        let apm = AudioProcessing::builder()
            .config(Config {
                echo_canceller: Some(EchoCanceller::default()),
                ..Default::default()
            })
            .capture_config(StreamConfig::new(abtastrate, 1))
            .render_config(StreamConfig::new(abtastrate, 1))
            .build();
        let mut e = Echounterdruecker {
            apm,
            referenz: [0.0; RAHMEN],
            referenz_pos: 0,
            mikro: [0.0; RAHMEN],
            mikro_pos: 0,
            aus: [0.0; RAHMEN],
            // Kein Rahmen fertig: die ersten Samples sind Stille.
            aus_pos: RAHMEN,
            scratch: [0.0; RAHMEN],
            bruecke: [0.0; BRUECKE_MAX],
            bruecke_pos: 0,
            still_seit: STILL_RAHMEN,
            ref_puffer: std::collections::VecDeque::new(),
            ref_basis: 0,
            mic_konsumiert: 0,
            mikro_warte: std::collections::VecDeque::new(),
            ref_minus_mic: None,
        };
        // Ein grober Startwert genügt; die Zuordnung macht der feste Vorlauf.
        let _ = e.apm.set_stream_delay_ms(0);
        e
    }

    /// Samples, um die der still/durchgeschaltete Weg (Brücke + Rahmen) verzögert.
    pub fn verzoegerung(&self) -> usize {
        RAHMEN + AEC3_VERZOEGERUNG
    }

    /// Verankert beide Ströme zeitlich: `ref_minus_mic` ist, um wie viele
    /// 16-kHz-Proben die Referenz-Probe 0 VOR der Mikrofon-Probe 0 aufgenommen
    /// wurde (positiv: der Systemton startete früher). Danach paart
    /// [`Echounterdruecker::stroeme`] `mic[k]` mit `ref[k + ref_minus_mic +
    /// VORLAUF]`. Nur der erste Aufruf zählt.
    pub fn verankern(&mut self, ref_minus_mic: i64) {
        if self.ref_minus_mic.is_none() {
            self.ref_minus_mic = Some(ref_minus_mic);
        }
    }

    /// Ein Sample: `mic` mit Echo hinein, Referenz `referenz` (was die Boxen
    /// spielen) dazu; heraus kommt das bereinigte Sample, einen Rahmen später.
    /// Gibt je Eingabe genau eine Ausgabe — die Brücke hält die Laufzeit.
    #[inline]
    pub fn process(&mut self, mic: f32, referenz: f32) -> f32 {
        // (0) Brücke: das trockene Mikrofon, um die Ausgabeverzögerung später.
        let trocken = self.bruecke[self.bruecke_pos];
        self.bruecke[self.bruecke_pos] = mic;
        self.bruecke_pos += 1;
        if self.bruecke_pos >= BRUECKE_MAX {
            self.bruecke_pos = 0;
        }

        // (1) Referenz einsammeln; ist ein Rahmen voll, lernt AEC3 daran.
        self.referenz[self.referenz_pos] = referenz;
        self.referenz_pos += 1;
        if self.referenz_pos == RAHMEN {
            self.referenz_pos = 0;
            let spitze = self.referenz[..RAHMEN]
                .iter()
                .fold(0.0f32, |a, v| a.max(v.abs()));
            self.still_seit = if spitze < STILL_SCHWELLE {
                (self.still_seit + 1).min(STILL_RAHMEN)
            } else {
                0
            };
            if self.still_seit < STILL_RAHMEN {
                let _ = self
                    .apm
                    .process_render_f32(&[&self.referenz[..RAHMEN]], &mut [&mut self.scratch[..]]);
            }
        }

        // (2) Mikrofon einsammeln; ist ein Rahmen voll, wird er bereinigt.
        self.mikro[self.mikro_pos] = mic;
        self.mikro_pos += 1;
        if self.mikro_pos == RAHMEN {
            self.mikro_pos = 0;
            if self.still_seit < STILL_RAHMEN {
                let _ = self
                    .apm
                    .process_capture_f32(&[&self.mikro[..RAHMEN]], &mut [&mut self.scratch[..]]);
                self.aus[..RAHMEN].copy_from_slice(&self.scratch[..RAHMEN]);
                self.aus_pos = 0;
            } else {
                // Nichts zu rechnen: die Brücke ist die Ausgabe.
                self.aus_pos = RAHMEN;
            }
        }

        // (3) Ausgeben, was vom letzten fertigen Rahmen übrig ist.
        if self.still_seit < STILL_RAHMEN && self.aus_pos < RAHMEN {
            let y = self.aus[self.aus_pos];
            self.aus_pos += 1;
            y
        } else {
            trocken
        }
    }

    /// Zwei Ströme mit getrennten Uhren (Mikrofon und Systemton), die in
    /// ungleich großen Stücken ankommen. Gepaart wird streng nach Probennummer
    /// mit festem Vorlauf: `mic[k]` bekommt `ref[k + VORLAUF]`; nach
    /// [`Echounterdruecker::verankern`] `ref[k + ref_minus_mic + VORLAUF]`
    /// (Referenzindizes < 0 zählen als Stille). Fehlt die nötige Referenz
    /// noch, wartet das Mikrofon (eigener Puffer), höchstens [`WARTEN_MAX`]
    /// über das Verarbeitbare hinaus; danach werden die ältesten Proben mit
    /// Referenz 0 verarbeitet und der Zähler läuft weiter. Später eintreffende
    /// Referenzproben mit schon vorbei gezogenen Nummern werden verworfen — so
    /// bleibt die Zuordnung auch nach einer Lücke exakt.
    ///
    /// Darf deshalb weniger Proben zurückgeben als hineingehen; den wartenden
    /// Rest schiebt [`Echounterdruecker::abschliessen`] durch.
    pub fn stroeme(&mut self, mic: &[f32], referenz_neu: &[f32]) -> Vec<f32> {
        self.ref_puffer.extend(referenz_neu.iter().copied());
        self.mikro_warte.extend(mic.iter().copied());
        self.raeumen();

        let versatz = self.ref_minus_mic.unwrap_or(0);
        let mut aus = Vec::with_capacity(mic.len());
        while let Some(&m) = self.mikro_warte.front() {
            let k = self.mic_konsumiert;
            let ref_num = k as i64 + versatz + VORLAUF as i64;
            let vorhanden = ref_num >= 0
                && (ref_num as u64) >= self.ref_basis
                && (ref_num as u64) < self.ref_basis + self.ref_puffer.len() as u64;
            if vorhanden {
                self.mikro_warte.pop_front();
                let r = self.ref_puffer[(ref_num as u64 - self.ref_basis) as usize];
                aus.push(self.process(m, r));
                self.mic_konsumiert += 1;
            } else if ref_num < 0 || self.mikro_warte.len() > WARTEN_MAX {
                // Referenzprobe liegt vor Probe 0 (Stille) oder der Puffer
                // stockt länger als WARTEN_MAX: ohne Referenz verarbeiten.
                self.mikro_warte.pop_front();
                aus.push(self.process(m, 0.0));
                self.mic_konsumiert += 1;
            } else {
                break;
            }
        }
        self.raeumen();
        aus
    }

    /// Schließt die Bereinigung ab: nimmt den letzten Systemton als Referenz
    /// und verarbeitet ALLE noch wartenden Mikrofonproben (fehlende Referenz
    /// = 0). Die interne Verzögerung von AEC3/Sammler muss nicht zusätzlich
    /// geleert werden — `process` gibt je Eingabe genau eine Ausgabe, also ist
    /// die Summe der Ausgaben von `stroeme` + `abschliessen` immer so lang wie
    /// die Summe der Mikrofon-Eingaben.
    pub fn abschliessen(&mut self, referenz_rest: &[f32]) -> Vec<f32> {
        self.ref_puffer.extend(referenz_rest.iter().copied());
        self.raeumen();
        let versatz = self.ref_minus_mic.unwrap_or(0);
        let mut aus = Vec::with_capacity(self.mikro_warte.len());
        while let Some(&m) = self.mikro_warte.front() {
            let k = self.mic_konsumiert;
            let ref_num = k as i64 + versatz + VORLAUF as i64;
            let r = if ref_num >= 0
                && (ref_num as u64) >= self.ref_basis
                && (ref_num as u64) < self.ref_basis + self.ref_puffer.len() as u64
            {
                self.ref_puffer[(ref_num as u64 - self.ref_basis) as usize]
            } else {
                0.0
            };
            self.mikro_warte.pop_front();
            aus.push(self.process(m, r));
            self.mic_konsumiert += 1;
        }
        self.raeumen();
        aus
    }

    /// Hält den Referenzpuffer klein und die Zuordnung exakt: vorn fallen
    /// Referenzproben weg, deren Mikrofon schon verarbeitet ist (Nummer <
    /// `mic_konsumiert + VORLAUF`). Weiter vorauslaufende Proben bleiben liegen
    /// — sie werden gebraucht, sobald das Mikrofon aufholt. Bei 1:1 laufenden
    /// Strömen (beide 16 kHz) hält der Puffer so nur den festen Vorlauf.
    fn raeumen(&mut self) {
        let versatz = self.ref_minus_mic.unwrap_or(0);
        let vorbei = (self.mic_konsumiert as i64 + versatz + VORLAUF as i64).max(0) as u64;
        while !self.ref_puffer.is_empty() && self.ref_basis < vorbei {
            self.ref_puffer.pop_front();
            self.ref_basis += 1;
        }
    }

    /// Ein ganzer Block: `mic` und `referenz` (gleiche Länge) sampleweise
    /// durchreichen; heraus kommt das bereinigte Mikrofon.
    pub fn process_block(&mut self, mic: &[f32], referenz: &[f32]) -> Vec<f32> {
        let n = mic.len().min(referenz.len());
        let mut aus = Vec::with_capacity(n);
        for i in 0..n {
            aus.push(self.process(mic[i], referenz[i]));
        }
        aus
    }
}

/// Rechnet aus den beiden Zeitankern (Probe 0 der Ströme in 16-kHz-Zählung),
/// um wie viele Proben die Referenz-Probe 0 VOR der Mikrofon-Probe 0 liegt.
/// Positiv: der Systemton startete früher. `Instant` lässt sich nicht negativ
/// subtrahieren, deshalb wird in beide Richtungen geprüft.
pub fn ref_minus_mic(
    mic_t0: std::time::Instant,
    ref_t0: std::time::Instant,
    abtastrate: u32,
) -> i64 {
    let rate = abtastrate as f64;
    if let Some(d) = mic_t0.checked_duration_since(ref_t0) {
        (d.as_secs_f64() * rate).round() as i64
    } else {
        let d = ref_t0.checked_duration_since(mic_t0).unwrap_or_default();
        -((d.as_secs_f64() * rate).round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Reproduzierbares Rauschen (xorshift), −1…1.
    struct Rauschen(u32);
    impl Rauschen {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
        }
    }

    fn leistung(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32
    }

    /// Der Zustand von AEC3 ist groß: auf einem Thread mit großem Stack bauen.
    fn neu() -> Box<Echounterdruecker> {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| Box::new(Echounterdruecker::neu(16_000)))
            .unwrap()
            .join()
            .unwrap()
    }

    /// Liefert `mic` in 1 280er-Stücken und `boxen` (die Referenz) in Stücken
    /// der Größenfolge `groessen` (0 = es wird nichts geliefert, die Referenz
    /// stockt), beginnend bei `start_ref`. Am Ende schiebt `abschliessen` den
    /// wartenden Rest mit der restlichen Referenz durch.
    fn stroeme_in_stuecken(
        aec: &mut Echounterdruecker,
        mic: &[f32],
        boxen: &[f32],
        start_ref: usize,
        groessen: &[usize],
    ) -> Vec<f32> {
        let mut aus = Vec::new();
        let (mut m_pos, mut r_pos) = (0usize, start_ref);
        let mut zug = 0usize;
        while m_pos < mic.len() {
            let m_bis = (m_pos + 1_280).min(mic.len());
            let g = groessen[zug % groessen.len()];
            let referenz: &[f32] = if g == 0 {
                &[]
            } else {
                let r_bis = (r_pos + g).min(boxen.len());
                let s = &boxen[r_pos..r_bis];
                r_pos = r_bis;
                s
            };
            zug += 1;
            aus.extend(aec.stroeme(&mic[m_pos..m_bis], referenz));
            m_pos = m_bis;
        }
        aus.extend(aec.abschliessen(&boxen[r_pos..]));
        aus
    }

    /// Mikrofon = Stimme + verzögertes Echo der Referenz; die Referenz ist
    /// Rauschen. AEC3 soll das Echo deutlich senken (Zahl im Test).
    #[test]
    fn reines_echo_wird_stark_gesenkt() {
        let mut aec = neu();
        let mut r = Rauschen(1);
        let rate = 16_000usize;
        let verz = 480; // 30 ms Laufzeit Boxen → Mikrofon
        let mut verlauf = vec![0.0f32; verz];
        let (mut mic, mut aus) = (Vec::new(), Vec::new());
        for i in 0..rate * 6 {
            let boxen = 0.3 * r.next();
            verlauf.push(boxen);
            // Nur das Echo (verzögert, gedämpft) liegt am Mikrofon an.
            let m = 0.5 * verlauf[verlauf.len() - 1 - verz];
            let a = aec.process(m, boxen);
            if i >= rate * 5 {
                mic.push(m);
                aus.push(a);
            }
        }
        let erle = 10.0 * (leistung(&mic) / leistung(&aus).max(1e-20)).log10();
        eprintln!("ERLE {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }

    /// Wie im echten Betrieb: Mikrofon und Systemton kommen in ungleich
    /// großen Stücken. Das Echo liegt — wie live gemessen — VOR der Referenz
    /// (`mic[k]` ist das Echo von `boxen[k + 30 ms]`, weil beide Ströme
    /// getrennte Uhren haben). Mit der Paarung nach Probennummer (fester
    /// Vorlauf) muss das Echo trotzdem wie bei sauberer Paarung sinken.
    #[test]
    fn ungleiche_stuecke_werden_abgeglichen() {
        let mut aec = neu();
        let mut r = Rauschen(7);
        let rate = 16_000usize;
        let vor = 480; // 30 ms: Echo liegt vor der Referenz
        let dauer = rate * 8;
        let mut boxen = vec![0.0f32; dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[i + vor];
        }
        // Mikrofon in 1 280er-Stücken, Referenz in wechselnden 1 000er-/
        // 1 560er-Stücken (gleiche Rate, andere Taktung).
        let aus = stroeme_in_stuecken(&mut aec, &mic, &boxen, 0, &[1_000, 1_560]);
        assert_eq!(aus.len(), mic.len());
        let ende = rate * 7;
        let erle = 10.0
            * (leistung(&mic[rate * 2..ende]) / leistung(&aus[rate * 2..ende]).max(1e-20)).log10();
        eprintln!("ERLE ungleich {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }

    /// Das Echo liegt 88 ms VOR der Referenz (wie live gemessen), plus etwas
    /// Nachhall; Stücke ungleich groß und die Referenz teils später geliefert
    /// (leere Stücke, dann Nachhol-Stücke). Mit dem festen Vorlauf muss das
    /// Echo ab Sekunde 2 deutlich sinken — mit dem alten Code (git stash), der
    /// nach Ankunft paart, schlägt genau dieser Test fehl.
    #[test]
    fn echo_vor_der_referenz_wird_mit_vorlauf_gesenkt() {
        let mut aec = neu();
        let mut r = Rauschen(9);
        let rate = 16_000usize;
        let vor = 1_408; // 88 ms
        let dauer = rate * 8;
        let mut boxen = vec![0.0f32; dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[i + vor] + 0.12 * boxen[i + vor - 160] + 0.06 * boxen[i + vor - 320];
        }
        // Ungleiche Stücke, die Referenz teils später: leeres Stück, dann
        // Nachhol-Stücke (2 × 1 280) — im Mittel 1:1, aber mit Aussetzern.
        let aus = stroeme_in_stuecken(&mut aec, &mic, &boxen, 0, &[0, 2_560]);
        assert_eq!(aus.len(), mic.len());
        let anfang = rate * 2;
        let erle = 10.0 * (leistung(&mic[anfang..]) / leistung(&aus[anfang..]).max(1e-20)).log10();
        eprintln!("ERLE Vorlauf {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }

    /// Ohne Referenz (nichts spielt) geht das Mikrofon unverändert durch.
    #[test]
    fn stille_referenz_laesst_das_mikrofon_durch() {
        let mut aec = neu();
        let mut r = Rauschen(7);
        let verzoegerung = aec.verzoegerung();
        let eingang: Vec<f32> = (0..24_000).map(|_| 0.2 * r.next()).collect();
        let aus: Vec<f32> = eingang.iter().map(|&x| aec.process(x, 0.0)).collect();
        let fehler: f32 = (verzoegerung..eingang.len())
            .map(|n| (aus[n] - eingang[n - verzoegerung]).abs())
            .fold(0.0, f32::max);
        let pegel = eingang.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(fehler < 0.05 * pegel, "Mikrofon wird verändert ({fehler})");
    }

    /// Beim Doppelsprechen (Stimme + Echo) bleibt die Stimme erhalten.
    #[test]
    fn stimme_bleibt_beim_doppelsprechen_erhalten() {
        let mut aec = neu();
        let mut r = Rauschen(3);
        let rate = 16_000usize;
        let verz = 480;
        let mut verlauf = vec![0.0f32; verz];
        // Erst lernen (nur Systemton) …
        for _ in 0..rate * 4 {
            let boxen = 0.3 * r.next();
            verlauf.push(boxen);
            let m = 0.5 * verlauf[verlauf.len() - 1 - verz];
            aec.process(m, boxen);
        }
        // … dann spricht jemand dazu (ein Ton, kein Rauschen).
        let mut stimme = Vec::new();
        let mut aus = Vec::new();
        for i in 0..rate {
            let boxen = 0.3 * r.next();
            verlauf.push(boxen);
            let t = i as f32 / rate as f32;
            let v = 0.15
                * (2.0 * std::f32::consts::PI * (220.0 + 4.0 * (t * 60.0).sin()) * i as f32
                    / rate as f32)
                    .sin();
            stimme.push(v);
            let m = 0.5 * verlauf[verlauf.len() - 1 - verz] + v;
            aus.push(aec.process(m, boxen));
        }
        let stimme_db = 10.0 * leistung(&stimme).log10();
        let doppel_db = 10.0 * leistung(&aus[aus.len() / 2..]).log10();
        assert!(
            (doppel_db - stimme_db).abs() < 5.0,
            "Stimme kommt nicht durch: {doppel_db:.1} dB statt {stimme_db:.1} dB"
        );
    }

    /// Dieselben Daten, dreimal anders geliefert — perfekte Stücke, Referenz
    /// in wechselnden Größen (teils kleiner = verspätet, teils größer = holt
    /// auf), Referenz voraus — müssen nach `abschliessen` bitgleich sein:
    /// gepaart wird nach Probennummer, nicht nach Ankunft oder Stückgrenzen.
    #[test]
    fn lieferung_aendert_das_ergebnis_nicht() {
        let rate = 16_000usize;
        let vor = 1_408; // 88 ms
        let dauer = rate * 4;
        let mut r = Rauschen(11);
        let mut boxen = vec![0.0f32; dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[i + vor] + 0.1 * boxen[i + vor - 160];
        }
        let mut a1 = neu();
        let aus1 = stroeme_in_stuecken(&mut a1, &mic, &boxen, 0, &[1_280]);
        let mut a2 = neu();
        let aus2 = stroeme_in_stuecken(&mut a2, &mic, &boxen, 0, &[960, 1_600]);
        let mut a3 = neu();
        let aus3 = stroeme_in_stuecken(&mut a3, &mic, &boxen, 0, &[4_800, 640, 1_920]);
        assert_eq!(aus1.len(), mic.len());
        assert_eq!(aus2.len(), mic.len());
        assert_eq!(aus3.len(), mic.len());
        for (x, y) in aus1.iter().zip(&aus2) {
            assert!((x - y).abs() < 1e-6, "abweichend: {x} gegen {y}");
        }
        for (x, y) in aus1.iter().zip(&aus3) {
            assert!((x - y).abs() < 1e-6, "abweichend: {x} gegen {y}");
        }
    }

    /// Fehlt die Referenz, wartet das Mikrofon höchstens 1 s (plus Rahmen);
    /// danach kommen wieder Ausgaben (mit Referenz 0). Kehrt die Referenz
    /// danach zurück — inklusive der verpassten Nummern —, stimmt die
    /// Zuordnung weiterhin und das Echo sinkt wieder deutlich.
    #[test]
    fn referenz_fehlt_mikrofon_wartet_hoechstens_eine_sekunde() {
        let rate = 16_000usize;
        let vor = 1_408; // 88 ms
        let dauer = rate * 4;
        let mut r = Rauschen(13);
        let mut boxen = vec![0.0f32; dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[i + vor];
        }
        let mut aec = neu();
        let mut aus = Vec::new();
        // Phase 1: 2 s Mikrofon ohne jede Referenz.
        let mut geliefert = 0usize;
        for m in mic[..rate * 2].chunks(1_280) {
            let vor_aus = aus.len();
            aus.extend(aec.stroeme(m, &[]));
            geliefert += m.len();
            // Spätestens nach WARTEN_MAX (1 s) + einem Rahmen kommt etwas.
            if geliefert > WARTEN_MAX + RAHMEN {
                assert!(aus.len() > vor_aus, "stroeme blockiert ohne Referenz");
            }
        }
        // Nach 2 s ohne Referenz dürfen genau WARTEN_MAX Proben noch warten.
        assert_eq!(geliefert - aus.len(), WARTEN_MAX);
        // Phase 2: die verpasste Referenz kommt auf einen Schlag nach, dann 1:1.
        aus.extend(aec.stroeme(&[], &boxen[..rate * 2]));
        let (mut m_pos, mut r_pos) = (rate * 2, rate * 2);
        while m_pos < mic.len() {
            let m_bis = (m_pos + 1_280).min(mic.len());
            let r_bis = (r_pos + 1_280).min(boxen.len());
            aus.extend(aec.stroeme(&mic[m_pos..m_bis], &boxen[r_pos..r_bis]));
            m_pos = m_bis;
            r_pos = r_bis;
        }
        aus.extend(aec.abschliessen(&boxen[r_pos..]));
        assert_eq!(aus.len(), mic.len());
        let anfang = rate * 3;
        let erle = 10.0 * (leistung(&mic[anfang..]) / leistung(&aus[anfang..]).max(1e-20)).log10();
        eprintln!("ERLE nach Lücke {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }

    /// Die Summe der Ausgaben von `stroeme` + `abschliessen` ist immer so lang
    /// wie die Summe der Mikrofon-Eingaben — auch ohne jede Referenz.
    #[test]
    fn laenge_stimmt_auch_ohne_referenz() {
        let mut aec = neu();
        let mut r = Rauschen(17);
        let mut eingabe = 0usize;
        let mut aus = Vec::new();
        for n in [1_000, 2_000, 500, 3_200, 128, 4_000, 1_280] {
            let stueck: Vec<f32> = (0..n).map(|_| 0.2 * r.next()).collect();
            aus.extend(aec.stroeme(&stueck, &[]));
            eingabe += n;
        }
        aus.extend(aec.abschliessen(&[]));
        assert_eq!(aus.len(), eingabe);
    }

    /// Der Versatz aus zwei Zeitankern ist vorzeichenrichtig und rundet.
    #[test]
    fn versatz_aus_zwei_ankern_ist_vorzeichenrichtig() {
        let t = Instant::now();
        assert_eq!(ref_minus_mic(t, t, 16_000), 0);
        // Systemton startete 1,4 s früher → positiv.
        let mic_t0 = t.checked_add(Duration::from_millis(1_400)).unwrap();
        assert_eq!(ref_minus_mic(mic_t0, t, 16_000), 22_400);
        // Mikrofon startete 0,5 s früher → negativ.
        let ref_t0 = t.checked_add(Duration::from_millis(500)).unwrap();
        assert_eq!(ref_minus_mic(t, ref_t0, 16_000), -8_000);
        // 100 µs bei 16 kHz = 1,6 Proben → rundet auf 2.
        let mic_t0 = t.checked_add(Duration::from_micros(100)).unwrap();
        assert_eq!(ref_minus_mic(mic_t0, t, 16_000), 2);
    }

    /// Liefert `mic` und `referenz` mit einem Zeitversatz ab: `versatz` > 0
    /// heißt, die Referenz beginnt `versatz` Proben vor dem Mikrofon (sie hat
    /// Vorsprung); `versatz` < 0 heißt, das Mikrofon beginnt vor der Referenz.
    fn verankert_abspielen(
        aec: &mut Echounterdruecker,
        mic: &[f32],
        referenz: &[f32],
        versatz: i64,
    ) -> Vec<f32> {
        let mut aus = Vec::new();
        let (mut m_pos, mut r_pos) = (0usize, 0usize);
        if versatz > 0 {
            // Die Referenz läuft schon, bevor das Mikrofon einsetzt.
            let vor = versatz as usize;
            aec.stroeme(&[], &referenz[..vor.min(referenz.len())]);
            r_pos = vor.min(referenz.len());
        } else {
            // Das Mikrofon läuft schon, bevor die Referenz einsetzt.
            let vor = (-versatz) as usize;
            aus.extend(aec.stroeme(&mic[..vor.min(mic.len())], &[]));
            m_pos = vor.min(mic.len());
        }
        while m_pos < mic.len() {
            let m_bis = (m_pos + 1_280).min(mic.len());
            let r_bis = (r_pos + 1_280).min(referenz.len());
            aus.extend(aec.stroeme(&mic[m_pos..m_bis], &referenz[r_pos..r_bis]));
            m_pos = m_bis;
            r_pos = r_bis;
        }
        aus.extend(aec.abschliessen(&referenz[r_pos..]));
        aus
    }

    /// Wie im Befund: der Systemton läuft 1,4 s vor dem Mikrofon los (die
    /// Referenz hat 1,4 s mehr Proben), das Echo liegt 88 ms vor der Referenz
    /// bei gleicher Zeit. Mit `verankern(1,4 s)` muss das Echo ab Sekunde 2
    /// stark sinken; ohne Verankern (alter Stand) bleibt es fast unverändert.
    #[test]
    fn spaet_startendes_mikrofon_wird_verankert() {
        let rate = 16_000usize;
        let vor = 1_408; // 88 ms Echo vor der Referenz
        let versatz = 22_400i64; // 1,4 s Vorsprung der Referenz
        let dauer = rate * 8;
        let mut r = Rauschen(23);
        let mut boxen = vec![0.0f32; versatz as usize + dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let referenz = boxen.clone();
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[versatz as usize + i + vor]
                + 0.12 * boxen[versatz as usize + i + vor - 160]
                + 0.06 * boxen[versatz as usize + i + vor - 320];
        }

        // Ohne Verankerung (alter Stand): nur der feste Vorlauf greift — die
        // Zuordnung ist um 1,4 s verrutscht, das Echo bleibt stehen.
        let mut aec_alt = neu();
        let aus_alt = verankert_abspielen(&mut aec_alt, &mic, &referenz, versatz);
        assert_eq!(aus_alt.len(), mic.len());
        let anfang = rate * 2;
        let erle_alt =
            10.0 * (leistung(&mic[anfang..]) / leistung(&aus_alt[anfang..]).max(1e-20)).log10();
        eprintln!("ERLE ohne Verankern {erle_alt:.1} dB");
        assert!(
            erle_alt < 15.0,
            "ohne Verankern müsste das Echo unbereinigt bleiben, ERLE {erle_alt:.1} dB"
        );

        // Mit Verankerung greift die Zuordnung exakt.
        let mut aec = neu();
        aec.verankern(versatz);
        let aus = verankert_abspielen(&mut aec, &mic, &referenz, versatz);
        assert_eq!(aus.len(), mic.len());
        let erle = 10.0 * (leistung(&mic[anfang..]) / leistung(&aus[anfang..]).max(1e-20)).log10();
        eprintln!("ERLE verankert {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }

    /// Umgekehrt: das Mikrofon startet 0,5 s vor dem Systemton (negativer
    /// Versatz). Auch dann muss die Verankerung das Echo ab Sekunde 2 senken.
    #[test]
    fn frueher_startendes_mikrofon_wird_verankert() {
        let rate = 16_000usize;
        let vor = 1_408; // 88 ms Echo vor der Referenz
        let versatz = -8_000i64; // Referenz beginnt 0,5 s nach dem Mikrofon
        let dauer = rate * 8;
        let mut r = Rauschen(29);
        // boxen ab Mikrofon-Zeit 0; die Referenz beginnt bei boxen[8000].
        let mut boxen = vec![0.0f32; dauer + vor + VORLAUF + 1_920];
        for b in boxen.iter_mut() {
            *b = 0.3 * r.next();
        }
        let mut mic = vec![0.0f32; dauer];
        for (i, m) in mic.iter_mut().enumerate() {
            *m = 0.5 * boxen[i + vor] + 0.12 * boxen[i + vor - 160] + 0.06 * boxen[i + vor - 320];
        }
        let referenz: Vec<f32> = boxen[(-versatz) as usize..].to_vec();

        let mut aec = neu();
        aec.verankern(versatz);
        let aus = verankert_abspielen(&mut aec, &mic, &referenz, versatz);
        assert_eq!(aus.len(), mic.len());
        let anfang = rate * 2;
        let erle = 10.0 * (leistung(&mic[anfang..]) / leistung(&aus[anfang..]).max(1e-20)).log10();
        eprintln!("ERLE früher {erle:.1} dB");
        assert!(erle > 15.0, "ERLE nur {erle:.1} dB");
    }
}
