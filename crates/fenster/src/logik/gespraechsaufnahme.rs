//! Geräte, Erkennungswarteschlange und Speicherung einer Mitschrift.
use super::*;
impl App {
    // MARK: Gespräche

    pub(super) fn gespraeche_lesen(&mut self) {
        self.m.gespraeche = gespraeche::auflisten();
    }

    /// Startet den einen Erkennungs-Arbeitsthread für Gespräche (eine
    /// Warteschlange, ein Thread); der Erkenner ist derselbe wie beim Diktat.
    pub(super) fn gespraech_arbeiter_starten(&mut self) {
        if self.gespraech_tx.is_some() {
            return;
        }
        let Some(e) = self.erkenner.clone() else {
            return;
        };
        let (tx, rx) = channel::<(String, Segment)>();

        let antwort = self.tx.clone();
        let wecken = self.wecker();
        let faden = std::thread::Builder::new()
            .name("gespraech-erkennen".into())
            .spawn(move || {
                // Sprechertrennung auf der Systemton-Spur: je Gespräch (Lauf)
                // eine frische Zuordnung; das Modell kommt, sobald es geladen ist.
                let mut stimmerkennung: Option<Stimmerkennung> = None;
                let mut stimmen = (String::new(), gespraech::Stimmen::default());
                while let Ok((lauf, segment)) = rx.recv() {
                    let t = std::time::Instant::now();
                    let ergebnis = e.erkennen(&segment.proben).map_err(|f| f.to_string());
                    let ms = t.elapsed().as_millis();
                    // Nur Zahlen ins Protokoll — nie erkannter Text.
                    let laenge_s = segment.ende_ms.saturating_sub(segment.start_ms) as f64 / 1000.0;
                    let spur_id = segment.spur.sprecher_id().to_string();
                    let mut sprecher_id = spur_id.clone();
                    if segment.spur == Spur::System {
                        if stimmerkennung.is_none() {
                            stimmerkennung = tonfeder_kern::stimmen::datei()
                                .and_then(|d| Stimmerkennung::laden(&d));
                        }
                        if let Some(se) = &stimmerkennung {
                            if stimmen.0 != lauf {
                                stimmen = (lauf.clone(), gespraech::Stimmen::default());
                            }
                            let sig = se.signatur(&segment.proben);
                            let n = stimmen.1.zuordnen(sig.as_deref(), laenge_s as f32);
                            sprecher_id = gespraech::person_id(n);
                        }
                    }
                    let leer = match &ergebnis {
                        Ok(t) if t.trim().is_empty() => ", leer",
                        Ok(_) => "",
                        Err(_) => ", Fehler",
                    };
                    protokoll!("gespraech: {sprecher_id} {laenge_s:.1} s in {ms} ms{leer}");
                    let _ = antwort.send(Nachricht::GespraechAbschnitt {
                        lauf,
                        spur_id,
                        sprecher_id,
                        start_ms: segment.start_ms,
                        ende_ms: segment.ende_ms,
                        ergebnis,
                    });
                    wecken();
                }
            });
        if faden.is_ok() {
            self.gespraech_tx = Some(tx);
        }
        self.arbeiter_merken(faden);
    }

    pub(super) fn gespraech_starten(&mut self, mikrofon_ich: bool) {
        if !self.m.bereit() {
            self.hinweis("Das Modell ist noch nicht bereit.");
            return;
        }
        if self.m.beschaeftigt() {
            self.hinweis("Bitte zuerst die laufende Aufnahme oder Erkennung abschließen.");
            return;
        }
        if !self.erkennung_bereit() {
            return;
        }
        let quelle = self.m.gespraech_quelle().map(Quelle::titel);
        match self.aufnahme_oeffnen(mikrofon_ich) {
            Ok(mi) => {
                // Das Stimmenmodell (28 MB) beim ersten Gespräch nachladen.
                if quelle.is_some() {
                    tonfeder_kern::stimmen::laden_falls_noetig(|| {});
                }

                let jetzt = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let g = Gespraech {
                    id: speicher::neue_id(),
                    titel: if mikrofon_ich && quelle.is_some() {
                        "Gespräch".into()
                    } else {
                        format!("Mitschrift · {}", quelle.as_deref().unwrap_or("Mikrofon"))
                    },
                    beginn: jetzt,
                    dauer: 0,
                    quelle: quelle.unwrap_or_else(|| "Mikrofon".into()),
                    abschnitte: Vec::new(),
                    sprecher: gespraech::standard_sprecher()
                        .into_iter()
                        .filter(|s| {
                            if s.ist_ich {
                                mikrofon_ich
                            } else {
                                mi.systemton_laeuft()
                            }
                        })
                        .collect(),
                    ..Default::default()
                };
                self.m.gespraech = GespraechZustand::Laeuft(GespraechLauf {
                    versatz_ms: 0,
                    spuren: [0.; 2],
                    pausiert: false,
                    gespraech: g,
                    systemton: mi.systemton_laeuft(),
                    systemton_hinweis: mi.system_hinweis().map(str::to_string),
                    offen: Vec::new(),
                    systemton_hoerbar: false,
                });
                self.mitschnitt = Some(mi);
                self.letzte_gespraech_sicherung = Instant::now();
                self.m.offen = Offen::Nichts;
            }
            Err(f) => {
                self.problem(f, None);
            }
        }
    }

    fn aufnahme_oeffnen(&self, mit_mikro: bool) -> Result<Mitschnitt, String> {
        let ziel = match self.m.gespraech_quelle().map(einzelquelle) {
            Some(Einzelquelle::Systemton(SystemtonZiel::Ausgang(Some(n)))) => {
                Some(SystemtonZiel::Gespraechsausgang(n))
            }
            Some(Einzelquelle::Systemton(z)) => Some(z),
            Some(Einzelquelle::Mikrofon(_)) => return Err("Ungültige Systemtonquelle.".into()),
            None => None,
        };
        Mitschnitt::starten(self.m.gespraech_mikrofon(), mit_mikro, ziel).map_err(|e| e.to_string())
    }

    fn erkennung_bereit(&mut self) -> bool {
        self.gespraech_arbeiter_starten();
        if self.gespraech_tx.is_none() {
            self.problem("Die Spracherkennung konnte nicht starten.", None);
            return false;
        }
        true
    }

    pub(super) fn gespraech_pause(&mut self) {
        let GespraechZustand::Laeuft(l) = &self.m.gespraech else {
            return;
        };
        if !l.pausiert {
            self.spuren_schliessen();
            self.gespraech_sichern();
            self.geraete_lesen();
            self.programme_lesen();
            return;
        }
        if !self.erkennung_bereit() {
            return;
        }
        match self.aufnahme_oeffnen(self.m.gespraech_mikrofon_ich) {
            Ok(mi) => {
                if let GespraechZustand::Laeuft(l) = &mut self.m.gespraech {
                    if let Some(q) = &self.m.einstellungen.gespraech_system {
                        l.gespraech.quelle = q.titel();
                    } else {
                        l.gespraech.quelle = "Mikrofon".into();
                    }
                    l.pausiert = false;
                    l.systemton = mi.systemton_laeuft();
                    l.systemton_hinweis = None;
                    self.mitschnitt = Some(mi);
                }
            }
            Err(f) => self.problem(f, None),
        }
    }

    fn spuren_schliessen(&mut self) {
        let Some(mi) = self.mitschnitt.take() else {
            return;
        };
        let dauer = mi.dauer_ms();
        // Eine Zeile mit Zahlen, die sagt, ob der Systemton mitlief und
        // ankam — die erste Frage, wenn nur „Ich“ im Gespräch steht.
        let systemton_lief = mi.systemton_laeuft();
        let systemton_spitze = mi.systemton_spitze_db();
        let hinweis = mi.system_hinweis().unwrap_or("").to_string();
        if let GespraechZustand::Laeuft(l) = &self.m.gespraech {
            let ich = l.gespraech.abschnitte_von(gespraech::ICH);
            let andere = l.gespraech.abschnitte.len() - ich;
            protokoll!(
                "gespraech: Ende nach {} s — ich {ich}, andere {andere} Abschnitte; Systemton {}, Spitze {systemton_spitze:.0} dB{}",
                dauer / 1000,
                if systemton_lief { "lief" } else { "aus" },
                if hinweis.is_empty() { String::new() } else { format!(" ({hinweis})") }
            );
        }
        let segmente = mi.beenden();
        if let GespraechZustand::Laeuft(l) = &mut self.m.gespraech {
            let fehlgeschlagen = einreihen(l, self.gespraech_tx.as_ref(), segmente).is_err();
            l.versatz_ms += dauer;
            l.gespraech.dauer = l.versatz_ms;
            l.spuren = [0.; 2];
            l.systemton_hinweis = None;
            l.pausiert = true;
            l.systemton_hoerbar = false;
            l.systemton = false;
            if fehlgeschlagen {
                self.gespraech_tx = None;
                self.problem("Erkennung unterbrochen. Der letzte Abschnitt fehlt.", None);
            }
        }
    }

    pub(super) fn gespraech_beenden(&mut self) {
        if !matches!(self.m.gespraech, GespraechZustand::Laeuft(_)) {
            return;
        }
        self.spuren_schliessen();
        let zustand = std::mem::replace(&mut self.m.gespraech, GespraechZustand::Start);
        if let GespraechZustand::Laeuft(l) = zustand {
            let g = l.gespraech;
            self.gespraech_sichern_einzel(&g);
            self.m.gespraech = GespraechZustand::Angesehen(g);
            self.m.gespraech_titel_bearbeiten = false;
            self.gespraeche_lesen();
        }
    }

    /// Jedes Bild: holt neue Proben, schneidet Abschnitte und gibt sie in die
    /// Erkennungs-Warteschlange; behandelt Mikrofon-Fehler wie beim Diktat.
    pub(super) fn gespraech_takt(&mut self) {
        let fehler = self.mitschnitt.as_ref().and_then(|m| m.mikro_fehler());
        if let Some(f) = fehler {
            self.gespraech_beenden();
            self.problem(f, Some(ProblemAktion::MikrofonEinstellungen));
            return;
        }
        if let Some(ersatz) = self.mitschnitt.as_ref().and_then(|m| m.mikro_ersatz()) {
            let gewaehlt = self.m.gespraech_mikrofon().unwrap_or("Mikrofon");
            self.hinweis(&format!(
                "{gewaehlt} ist gerade nicht da, aufgenommen wird mit {ersatz}"
            ));
        }
        let Some(mi) = self.mitschnitt.as_mut() else {
            return;
        };
        let segmente = mi.takt();
        let fehler = mi.quelle_fehler();
        let systemton = mi.systemton_laeuft();
        let systemton_hoerbar = mi.systemton_hoerbar();
        let system_hinweis = mi
            .system_hinweis()
            .map(|f| format!("Nur Mikrofon aktiv. Systemton ausgefallen – {f}"))
            .or_else(|| mi.systemton_warnung().map(str::to_string));
        let dauer = mi.dauer_ms();
        let GespraechZustand::Laeuft(l) = &self.m.gespraech else {
            return;
        };
        let versatz = l.versatz_ms;
        if let GespraechZustand::Laeuft(l) = &mut self.m.gespraech {
            if einreihen(l, self.gespraech_tx.as_ref(), segmente).is_err() {
                self.gespraech_tx = None;
                self.spuren_schliessen();
                self.gespraech_sichern();
                self.problem("Erkennung unterbrochen. Der letzte Abschnitt fehlt. Mit Fortsetzen erneut starten.",None);
                return;
            }
            l.spuren = mi.spuren();
            l.systemton = systemton;
            l.systemton_hoerbar = systemton_hoerbar;
            l.systemton_hinweis = system_hinweis;
            l.gespraech.dauer = versatz + dauer;
        }
        if let Some(f) = fehler {
            self.gespraech_beenden();
            self.problem(
                format!("Aufnahme beendet. Keine Tonquelle mehr verfügbar – {f}"),
                None,
            );
            return;
        }
        if self.letzte_gespraech_sicherung.elapsed() >= Duration::from_secs(10) {
            self.letzte_gespraech_sicherung = Instant::now();
            self.gespraech_sichern();
        }
    }

    pub(super) fn gespraech_sichern(&mut self) {
        let g = match &self.m.gespraech {
            GespraechZustand::Laeuft(l) => l.gespraech.clone(),
            GespraechZustand::Angesehen(g) => g.clone(),
            GespraechZustand::Start => return,
        };
        self.gespraech_sichern_einzel(&g);
        if let Some(e) = self.m.gespraeche.iter_mut().find(|e| e.id == g.id) {
            *e = g;
        }
    }

    pub(super) fn gespraech_sichern_einzel(&mut self, g: &Gespraech) {
        if let Err(f) = gespraeche::speichern(g) {
            protokoll!("gespraech: nicht gesichert: {f}");
            self.problem(
                format!("Mitschrift nicht gespeichert. Bitte kopiere den Text. {f}"),
                None,
            );
        }
    }

    /// Das gerade gezeigte Gespräch (laufend oder angesehen).
    pub(super) fn gespraech_aktuell(&self) -> Option<&Gespraech> {
        match &self.m.gespraech {
            GespraechZustand::Laeuft(l) => Some(&l.gespraech),
            GespraechZustand::Angesehen(g) => Some(g),
            GespraechZustand::Start => None,
        }
    }

    pub(super) fn gespraech_als_text(&self) -> Option<String> {
        let g = self.gespraech_aktuell()?;
        let mut aus = format!("{}\n\n", g.titel);
        for a in &g.abschnitte {
            let name = g.sprecher_name(&a.sprecher_id);
            aus.push_str(&format!("{} ({}): {}\n", name, mm_ss(a.start_ms), a.text));
        }
        Some(aus)
    }

    pub(super) fn gespraech_als_markdown(&self) -> Option<String> {
        let g = self.gespraech_aktuell()?;
        let mut aus = format!("# {}\n\n", g.titel);
        for a in &g.abschnitte {
            let name = g.sprecher_name(&a.sprecher_id);
            aus.push_str(&format!(
                "**{}** · {}: {}\n\n",
                name,
                mm_ss(a.start_ms),
                a.text
            ));
        }
        Some(aus)
    }
}

/// Auch Reststücke beim Pausieren gehören noch zum bisherigen Zeitversatz.
fn einreihen(
    l: &mut GespraechLauf,
    tx: Option<&Sender<(String, Segment)>>,
    segmente: Vec<Segment>,
) -> Result<(), ()> {
    for mut s in segmente {
        s.start_ms += l.versatz_ms;
        s.ende_ms += l.versatz_ms;
        let offen = OffenerAbschnitt {
            sprecher_id: s.spur.sprecher_id().to_string(),
            start_ms: s.start_ms,
            ende_ms: s.ende_ms,
        };
        tx.ok_or(())?
            .send((l.gespraech.id.clone(), s))
            .map_err(|_| ())?;
        l.offen.push(offen);
    }
    Ok(())
}

#[test]
fn reststueck_nach_pause_und_abbruch_der_erkennung() {
    let (tx, rx) = channel();
    let mut l = GespraechLauf {
        versatz_ms: 4000,
        spuren: [0.; 2],
        pausiert: false,
        gespraech: Gespraech {
            id: "test".into(),
            ..Default::default()
        },
        systemton: true,
        systemton_hinweis: None,
        offen: vec![],
        systemton_hoerbar: true,
    };
    let rest = || {
        vec![Segment {
            spur: Spur::System,
            start_ms: 50,
            ende_ms: 250,
            proben: vec![0.1],
        }]
    };
    einreihen(&mut l, Some(&tx), rest()).unwrap();
    let (id, s) = rx.try_recv().unwrap();
    assert_eq!(id, "test");
    assert_eq!((s.start_ms, s.ende_ms), (4050, 4250));
    assert_eq!(l.offen[0].start_ms, s.start_ms);
    drop(rx);
    assert!(einreihen(&mut l, Some(&tx), rest()).is_err());
    assert_eq!(l.offen.len(), 1);
}
