//! Die Icons des Fensters (Lucide, ISC). Ein Summentyp: eine Ansicht kann
//! kein Icon verlangen, das es nicht gibt. Die SVGs sind weiß und werden beim
//! Zeichnen eingefärbt.

use egui::Color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Mikrofon,
    Stopp,
    Tastatur,
    Schloss,
    Globus,
    Ordner,
    Einstellungen,
    Kopieren,
    Sichern,
    Bearbeiten,
    Erledigt,
    Auswahl,
    Welle,
    Papierkorb,
    Schliessen,
    Mehr,
    Hinweis,
    Datei,
    Haken,
    Minimieren,
    Maximieren,
    Laden,
    Personen,
    Lautsprecher,
    Programm,
    Ohr,
}

impl Icon {
    pub fn quelle(self) -> egui::ImageSource<'static> {
        match self {
            Icon::Mikrofon => egui::include_image!("../icons/mic.svg"),
            Icon::Stopp => egui::include_image!("../icons/square.svg"),
            Icon::Tastatur => egui::include_image!("../icons/keyboard.svg"),
            Icon::Schloss => egui::include_image!("../icons/lock.svg"),
            Icon::Globus => egui::include_image!("../icons/globe.svg"),
            Icon::Ordner => egui::include_image!("../icons/folder.svg"),
            Icon::Einstellungen => egui::include_image!("../icons/settings.svg"),
            Icon::Kopieren => egui::include_image!("../icons/copy.svg"),
            Icon::Sichern => egui::include_image!("../icons/download.svg"),
            Icon::Bearbeiten => egui::include_image!("../icons/pencil.svg"),
            Icon::Erledigt => egui::include_image!("../icons/circle-check.svg"),
            Icon::Auswahl => egui::include_image!("../icons/chevrons-up-down.svg"),
            Icon::Welle => egui::include_image!("../icons/audio-lines.svg"),
            Icon::Papierkorb => egui::include_image!("../icons/trash-2.svg"),
            Icon::Schliessen => egui::include_image!("../icons/x.svg"),
            Icon::Mehr => egui::include_image!("../icons/ellipsis.svg"),
            Icon::Hinweis => egui::include_image!("../icons/circle-alert.svg"),
            Icon::Datei => egui::include_image!("../icons/file-audio.svg"),
            Icon::Haken => egui::include_image!("../icons/check.svg"),
            Icon::Minimieren => egui::include_image!("../icons/minus.svg"),
            Icon::Maximieren => egui::include_image!("../icons/maximize-2.svg"),
            Icon::Laden => egui::include_image!("../icons/arrow-down-to-line.svg"),
            Icon::Personen => egui::include_image!("../icons/users.svg"),
            Icon::Lautsprecher => egui::include_image!("../icons/volume-2.svg"),
            Icon::Programm => egui::include_image!("../icons/app-window.svg"),
            Icon::Ohr => egui::include_image!("../icons/ear.svg"),
        }
    }

    pub fn bild(self, groesse: f32, farbe: Color32) -> egui::Image<'static> {
        egui::Image::new(self.quelle())
            .tint(farbe)
            .fit_to_exact_size(egui::vec2(groesse, groesse))
    }

    /// Zeichnet das Icon zentriert in `rechteck`.
    pub fn malen(self, ui: &egui::Ui, rechteck: egui::Rect, farbe: Color32) {
        self.bild(rechteck.width().min(rechteck.height()), farbe)
            .paint_at(ui, rechteck);
    }
}
