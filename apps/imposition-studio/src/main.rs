#![cfg_attr(windows, windows_subsystem = "windows")]
//! Imposition Studio: open a PDF, choose how it lies on the press sheet, look at the sheets, save them.

mod draft;

use std::path::PathBuf;
use std::sync::Arc;

use draft::{CROPS, Draft, LAYOUTS};
use egui::{ColorImage, TextureHandle, TextureOptions};
use pdfcraft_engine::{Session, export};

/// A PDF that is open: where it came from and its bytes.
struct Source {
    path: PathBuf,
    bytes: Arc<Vec<u8>>,
    pages: usize,
}

/// The sheets made from the source with the current settings.
struct Sheets {
    bytes: Vec<u8>,
    count: usize,
}

struct App {
    source: Option<Source>,
    draft: Draft,
    sheets: Option<Sheets>,
    /// What went wrong, in words, shown in place of the preview.
    problem: Option<String>,
    /// The settings the sheets were last made with, so they are only remade when changed.
    made_with: Option<Draft>,
    shown: usize,
    texture: Option<(usize, TextureHandle)>,
    status: String,
}

impl App {
    fn new() -> Self {
        Self { source: None, draft: Draft::default(), sheets: None, problem: None, made_with: None, shown: 0, texture: None, status: String::new() }
    }

    fn open(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() else { return };
        self.load(path);
    }

    /// Opens the PDF at `path`.
    fn load(&mut self, path: PathBuf) {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let bytes = Arc::new(bytes);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match Session::new().page_count_of(&name, &bytes) {
                    Ok(pages) => {
                        self.source = Some(Source { path, bytes, pages });
                        self.made_with = None;
                        self.status = format!("Opened {name}");
                    }
                    Err(e) => self.problem = Some(format!("{name} could not be opened: {e}")),
                }
            }
            Err(e) => self.problem = Some(format!("The file could not be read: {e}")),
        }
    }

    /// Makes the sheets again when the settings or the file have changed.
    fn refresh(&mut self) {
        let Some(source) = &self.source else { return };
        if self.made_with.as_ref() == Some(&self.draft) {
            return;
        }
        self.made_with = Some(self.draft.clone());
        self.texture = None;
        let name = source.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut session = Session::new();
        let result = session.open(name.clone(), None, source.bytes.clone(), None).map_err(|e| e.to_string()).and_then(|id| {
            let sheets = session.impose_pdf(id, &self.draft.template_json()).map_err(|e| e.to_string());
            session.close(id);
            sheets
        });
        match result.and_then(|bytes| {
            let count = Session::new().page_count_of("sheets.pdf", &Arc::new(bytes.clone())).map_err(|e| e.to_string())?;
            Ok(Sheets { bytes, count })
        }) {
            Ok(sheets) => {
                self.shown = self.shown.min(sheets.count.saturating_sub(1));
                self.sheets = Some(sheets);
                self.problem = None;
            }
            Err(e) => {
                self.sheets = None;
                self.problem = Some(e);
            }
        }
    }

    fn save(&mut self) {
        let (Some(source), Some(sheets)) = (&self.source, &self.sheets) else { return };
        let stem = source.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
        let Some(target) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{stem}-imposed.pdf")).save_file() else { return };
        self.status = match std::fs::write(&target, &sheets.bytes) {
            Ok(()) => format!("Saved {}", target.display()),
            Err(e) => format!("Could not save: {e}"),
        };
    }

    /// The picture of the sheet being looked at.
    fn picture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        if self.texture.as_ref().is_none_or(|(n, _)| *n != self.shown) {
            let sheets = self.sheets.as_ref()?;
            let image = render(&sheets.bytes, self.shown).ok()?;
            self.texture = Some((self.shown, ctx.load_texture("sheet", image, TextureOptions::LINEAR)));
        }
        self.texture.as_ref().map(|(_, t)| t)
    }
}

/// Draws one page of `bytes` as a picture.
fn render(bytes: &[u8], page: usize) -> Result<ColorImage, String> {
    let mut session = Session::new();
    let id = session.open("sheets.pdf", None, Arc::new(bytes.to_vec()), None).map_err(|e| e.to_string())?;
    let png = export::Exporter::new(session.get(id).ok_or("the sheets are gone")?).png(page, 110.0)?;
    let image = craft_image_codecs::decode(&png).map_err(|e| e.to_string())?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let data = image.as_u8().ok_or("unexpected picture format")?;
    Ok(match image.layout().channels() as usize {
        4 => ColorImage::from_rgba_unmultiplied([w, h], data),
        3 => ColorImage::from_rgb([w, h], data),
        _ => ColorImage::from_gray([w, h], data),
    })
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.refresh();
        let ctx = ui.ctx().clone();
        egui::Panel::left("settings").resizable(false).default_size(300.0).show(ui, |ui| {
            ui.heading("Imposition Studio");
            if ui.button("Open PDF…").clicked() {
                self.open();
            }
            match &self.source {
                Some(s) => ui.label(format!("{} — {} pages", s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), s.pages)),
                None => ui.label("No file open"),
            };
            ui.separator();
            settings(ui, &mut self.draft);
            ui.separator();
            let can_save = self.sheets.is_some();
            if ui.add_enabled(can_save, egui::Button::new("Save imposed PDF…")).clicked() {
                self.save();
            }
            ui.label(&self.status);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(problem) = &self.problem {
                ui.colored_label(ui.visuals().error_fg_color, problem);
                return;
            }
            let Some(count) = self.sheets.as_ref().map(|s| s.count) else {
                ui.label("Open a PDF to see it laid out on press sheets.");
                return;
            };
            ui.horizontal(|ui| {
                if ui.add_enabled(self.shown > 0, egui::Button::new("Previous")).clicked() {
                    self.shown -= 1;
                }
                ui.label(format!("Sheet side {} of {}", self.shown + 1, count));
                if ui.add_enabled(self.shown + 1 < count, egui::Button::new("Next")).clicked() {
                    self.shown += 1;
                }
            });
            if let Some(texture) = self.picture(&ctx) {
                let size = texture.size_vec2();
                let room = ui.available_size();
                let scale = (room.x / size.x).min(room.y / size.y).min(1.0).max(0.05);
                ui.centered_and_justified(|ui| ui.image((texture.id(), size * scale)));
            }
        });
    }
}

fn settings(ui: &mut egui::Ui, d: &mut Draft) {
    egui::ComboBox::from_label("Layout").selected_text(draft::layout_name(&d.layout)).show_ui(ui, |ui| {
        for l in LAYOUTS {
            ui.selectable_value(&mut d.layout, l.to_string(), draft::layout_name(l));
        }
    });
    ui.horizontal(|ui| {
        ui.label("Sheet (mm)");
        ui.add(egui::DragValue::new(&mut d.sheet_w).range(20.0..=5000.0).suffix(" w"));
        ui.add(egui::DragValue::new(&mut d.sheet_h).range(20.0..=5000.0).suffix(" h"));
    });
    let grid = d.layout == "sequential" || d.layout == "cut_and_collate";
    ui.add_enabled_ui(grid, |ui| {
        ui.horizontal(|ui| {
            ui.label("Pages across / down");
            ui.add(egui::DragValue::new(&mut d.cols).range(1..=20));
            ui.add(egui::DragValue::new(&mut d.rows).range(1..=20));
        });
    });
    ui.checkbox(&mut d.auto_gutter, "Work out the gap between pages");
    ui.add_enabled_ui(!d.auto_gutter, |ui| {
        ui.horizontal(|ui| {
            ui.label("Gap (mm)");
            ui.add(egui::DragValue::new(&mut d.gutter).range(0.0..=200.0));
        });
    });
    ui.horizontal(|ui| {
        ui.label("Bleed (mm)");
        ui.add(egui::DragValue::new(&mut d.bleed).range(0.0..=50.0).speed(0.1));
    });
    egui::ComboBox::from_label("Crop marks").selected_text(draft::crop_name(&d.crop)).show_ui(ui, |ui| {
        for c in CROPS {
            ui.selectable_value(&mut d.crop, c.to_string(), draft::crop_name(c));
        }
    });
    let booklet = d.layout == "saddle_stitch";
    ui.add_enabled_ui(booklet, |ui| {
        ui.checkbox(&mut d.fold, "Fold marks");
        ui.horizontal(|ui| {
            ui.label("Creep per sheet (mm)");
            ui.add(egui::DragValue::new(&mut d.creep).range(0.0..=10.0).speed(0.05));
        });
    });
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 800.0]).with_title("Imposition Studio"),
        ..Default::default()
    };
    eframe::run_native("Imposition Studio", options, Box::new(|_| {
        let mut app = App::new();
        // A file given on the command line (or "Open with") is opened at once.
        if let Some(path) = std::env::args_os().nth(1) {
            app.load(PathBuf::from(path));
        }
        Ok(Box::new(app))
    }))
}
