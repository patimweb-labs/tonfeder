//! Tonfeder — Diktieren, lokal. Ein Fenster für macOS, Linux und Windows.

// Release-Builds laufen unter Windows ohne Konsolenfenster.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use tonfeder_fenster::logik::App;
use tonfeder_fenster::modell::Plattform;
use tonfeder_kern::aktualisierung;
use tonfeder_oberflaeche::{egui, thema};

struct Fenster(App);

impl eframe::App for Fenster {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.takt(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.0.abschliessen();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.zeichnen(ui);
        self.0.bild_pruefen(ui.ctx());
        if cfg!(target_os = "macos") {
            tonfeder_kern::system::fensterknoepfe(
                frame,
                tonfeder_oberflaeche::thema::SIZE_KOPF as f64,
                tonfeder_oberflaeche::thema::SIZE_AMPEL_ABSTAND as f64,
            );
        }
    }
}

fn main() -> eframe::Result {
    // Der Selbsttest vor allem anderen: kein Protokoll, kein Fenster. Er ist
    // die Frage „startet diese Fassung überhaupt?“ — vor jedem Tausch gestellt.
    if std::env::args().any(|a| a == "--selbsttest") {
        println!(
            "Tonfeder {} – Selbsttest in Ordnung",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    // Ein Absturz (Panik) im Hauptthread beendet die App ohne Absturzbericht;
    // aus dem Finder/Startmenü gestartet geht stderr verloren. Deshalb Ort und
    // Meldung ins Protokoll — nie Audio oder Text, nur was der Code meldet.
    let vorher = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let meldung = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let ort = info
            .location()
            .map(|o| format!("{}:{}", o.file(), o.line()))
            .unwrap_or_default();
        let faden = std::thread::current().name().unwrap_or("?").to_string();
        tonfeder_kern::protokoll::schreiben(&format!("panik in {faden} bei {ort}: {meldung}"));
        vorher(info);
    }));
    let args: Vec<String> = std::env::args().collect();
    // `tonfeder --toggle`: an ein Tastenkürzel des Desktops binden.
    if args.iter().any(|a| a == "--toggle") {
        if tonfeder_kern::einzeln::senden("toggle") {
            return Ok(());
        }
        eprintln!("Tonfeder läuft nicht.");
        std::process::exit(1);
    }
    // Nach einem Update: die alte Fassung beendet sich gerade.
    if args.iter().any(|a| a == aktualisierung::NACH_UPDATE) {
        aktualisierung::auf_alte_warten();
    }
    // Läuft schon eine? Dann nur nach vorn holen.
    if tonfeder_kern::einzeln::senden("zeigen") {
        return Ok(());
    }
    // Die neue Fassung hat ihren Start nicht bewiesen: zurück auf die alte.
    let daten = tonfeder_kern::pfade::daten();
    if aktualisierung::marke_da(&daten) {
        if let Some(alt) = aktualisierung::rueckfall(&daten, &aktualisierung::Aufstellung::dieses())
        {
            let _ = std::process::Command::new(alt)
                .arg(aktualisierung::NACH_UPDATE)
                .spawn();
            return Ok(());
        }
    }
    // Nach einem Update aus der Leiste heraus: wieder nur das Symbol.
    let versteckt = args.iter().any(|a| a == aktualisierung::VERSTECKT)
        && tonfeder_kern::system::fenster_versteckbar();
    let plattform = if cfg!(target_os = "macos") {
        Plattform::Mac
    } else if cfg!(target_os = "windows") {
        Plattform::Windows
    } else {
        Plattform::Linux
    };
    // Mac: das Icon so, wie macOS es im Dock zeigt (Scripts/dock-icon.swift) —
    // ohne Fenstersymbol setzt eframe sein eigenes Logo. Linux/Windows: die Kachel.
    let symbol = match plattform {
        Plattform::Mac => {
            eframe::icon_data::from_png_bytes(include_bytes!("../../oberflaeche/icons/dock.png"))
                .ok()
        }
        _ => {
            eframe::icon_data::from_png_bytes(include_bytes!("../../oberflaeche/icons/appicon.png"))
                .ok()
        }
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Tonfeder")
        .with_app_id("com.patimweb.Tonfeder")
        .with_inner_size([1080.0, 700.0])
        .with_min_inner_size([thema::SIZE_MINIMUM, thema::SIZE_MIN_HOEHE])
        .with_drag_and_drop(true)
        .with_visible(!versteckt);
    if let Some(s) = symbol {
        viewport = viewport.with_icon(s);
    }
    viewport = match plattform {
        // Inhalt bis unter die Titelleiste, Knöpfe bleiben nativ.
        Plattform::Mac => viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        // Eigene Knöpfe im Kopf, wie im Rest des Fensters gezeichnet.
        Plattform::Linux | Plattform::Windows => viewport.with_decorations(false),
    };
    // 4× MSAA: glättet auch die selbstgezeichneten Verläufe (Kugel, Welle).
    #[allow(unused_mut)]
    let mut optionen = eframe::NativeOptions {
        viewport,
        multisampling: 4,
        ..Default::default()
    };
    // Linux: über XWayland, damit Schließen in den Infobereich wie auf dem Mac
    // geht (siehe `system::x11_bevorzugen`).
    #[cfg(target_os = "linux")]
    if tonfeder_kern::system::x11_bevorzugen() {
        optionen.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            b.with_x11();
        }));
    }
    eframe::run_native(
        "Tonfeder",
        optionen,
        Box::new(move |cc| Ok(Box::new(Fenster(App::neu(&cc.egui_ctx, plattform))))),
    )
}
