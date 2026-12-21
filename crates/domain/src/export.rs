//! Gemeinsame Exportformate für Diktate und Mitschriften.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
    Srt,
}
impl Format {
    pub fn endung(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Srt => "srt",
        }
    }
}
fn zeit(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
pub fn srt(zeilen: impl IntoIterator<Item = (u64, u64, String)>) -> String {
    let mut text = String::new();
    let mut n = 0;
    for (start, ende, inhalt) in zeilen {
        let zeile = inhalt.split_whitespace().collect::<Vec<_>>().join(" ");
        if zeile.is_empty() {
            continue;
        }
        n += 1;
        text.push_str(&format!(
            "{n}\n{} --> {}\n{zeile}\n\n",
            zeit(start),
            zeit(ende.max(start.saturating_add(1)))
        ));
    }
    text
}

#[test]
fn untertitel_mit_stunden_leerzeilen_und_null_dauer() {
    assert_eq!(
        srt([
            (0, 23, " ".into()),
            (3_661_250, 3_661_250, "Hallo\n\nWelt".into())
        ]),
        "1\n01:01:01,250 --> 01:01:01,251\nHallo Welt\n\n"
    );
}
