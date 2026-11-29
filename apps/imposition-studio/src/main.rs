#![cfg_attr(windows, windows_subsystem = "windows")]
//! Imposition Studio: open a PDF, choose how it lies on the press sheet, look at the sheets, save them.

mod draft;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use draft::{CROPS, Draft, Edit, LAYOUTS, PAPERS};
use egui::{ColorImage, TextureHandle, TextureOptions};
use pdfcraft_engine::{DocId, Session, export};

/// A PDF that is open: where it came from and its bytes.
struct Source {
    path: PathBuf,
    bytes: Arc<Vec<u8>>,
    pages: usize,
}

/// The sheets made from the source with the current settings, kept open so each side can be drawn on demand.
struct Sheets {
    bytes: Vec<u8>,
    count: usize,
    session: Session,
    id: DocId,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Overview,
    Single,
}

/// What is remembered between runs.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Remembered {
    draft: Draft,
    inches: bool,
}

struct App {
    source: Option<Source>,
    draft: Draft,
    inches: bool,
    sheets: Option<Sheets>,
    /// What went wrong, in words, shown in place of the preview.
    problem: Option<String>,
    /// The settings the sheets were last made with, so they are only remade when changed.
    made_with: Option<(Draft, String, bool)>,
    /// Which pages go on the sheets: blank for all, or like 7,8,10-12.
    range: String,
    reverse: bool,
    range_problem: Option<String>,
    /// The change being set up in the "One sheet" view.
    new_position: u32,
    new_action: String,
    new_page: u32,
    all_sheets: bool,
    /// Set when a click on the picture chose a position, so the change panel opens.
    edit_open: bool,
    view: View,
    shown: usize,
    /// 0 = fit the window; otherwise a multiple of the fitted size.
    zoom: f32,
    big: Option<(usize, TextureHandle)>,
    thumbs: HashMap<usize, TextureHandle>,
    status: String,
}

impl App {
    fn new(saved: Remembered) -> Self {
        Self {
            source: None,
            draft: saved.draft,
            inches: saved.inches,
            sheets: None,
            problem: None,
            made_with: None,
            range: String::new(),
            reverse: false,
            range_problem: None,
            new_position: 1,
            new_action: "empty".into(),
            new_page: 1,
            all_sheets: false,
            edit_open: false,
            view: View::Overview,
            shown: 0,
            zoom: 0.0,
            big: None,
            thumbs: HashMap::new(),
            status: String::new(),
        }
    }

    fn open(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() else { return };
        self.load(path);
    }

    /// Opens the PDF at `path`.
    fn load(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(&path) {
            Ok(bytes) => {
                let bytes = Arc::new(bytes);
                match Session::new().page_count_of(&name, &bytes) {
                    Ok(pages) => {
                        self.source = Some(Source { path, bytes, pages });
                        self.made_with = None;
                        self.problem = None;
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
        let key = (self.draft.clone(), self.range.clone(), self.reverse);
        if self.made_with.as_ref() == Some(&key) {
            return;
        }
        self.made_with = Some(key);
        let name = source.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let pages = match draft::pages_to_impose(&self.range, source.pages, self.reverse) {
            Ok(p) => p,
            Err(e) => {
                // Keep the sheets already made; say what is wrong with the range.
                self.range_problem = Some(e);
                return;
            }
        };
        self.range_problem = None;
        self.big = None;
        self.thumbs.clear();
        let all_in_order = pages.len() == source.pages && pages.iter().enumerate().all(|(i, &p)| i == p);
        let mut work = Session::new();
        let made = work.open(name, None, source.bytes.clone(), None).map_err(|e| e.to_string()).and_then(|id| {
            let result = (|| {
                let bytes = if all_in_order { None } else { Some(work.extract(id, &pages).map_err(|e| e.to_string())?) };
                match bytes {
                    None => work.impose_pdf(id, &self.draft.template_json()).map_err(|e| e.to_string()),
                    Some(bytes) => {
                        let mut part = Session::new();
                        let pid = part.open("pages.pdf", None, bytes, None).map_err(|e| e.to_string())?;
                        part.impose_pdf(pid, &self.draft.template_json()).map_err(|e| e.to_string())
                    }
                }
            })();
            work.close(id);
            result
        });
        let opened = made.and_then(|bytes| {
            let shared = Arc::new(bytes.clone());
            let count = Session::new().page_count_of("sheets.pdf", &shared).map_err(|e| e.to_string())?;
            let mut session = Session::new();
            let id = session.open("sheets.pdf", None, shared, None).map_err(|e| e.to_string())?;
            Ok(Sheets { bytes, count, session, id })
        });
        match opened {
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
        let Some(target) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{stem}-imposed.pdf")).save_file() else {
            return;
        };
        self.status = match std::fs::write(&target, &sheets.bytes) {
            Ok(()) => format!("Saved {}", target.display()),
            Err(e) => format!("Could not save: {e}"),
        };
    }

    fn save_preset(&mut self) {
        let Some(target) = rfd::FileDialog::new().add_filter("Imposition preset", &["json"]).set_file_name("preset.json").save_file() else { return };
        self.status = match serde_json::to_string_pretty(&self.draft)
            .map_err(|e| e.to_string())
            .and_then(|t| std::fs::write(&target, t).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("Preset saved to {}", target.display()),
            Err(e) => format!("Could not save the preset: {e}"),
        };
    }

    fn load_preset(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Imposition preset", &["json"]).pick_file() else { return };
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Draft>(&t).map_err(|e| e.to_string())) {
            Ok(d) => {
                self.draft = d;
                self.status = format!("Preset loaded from {}", path.display());
            }
            Err(e) => self.status = format!("That file is not a preset: {e}"),
        }
    }

    /// Draws side `n` of the sheets at `dpi`.
    fn draw(&mut self, ctx: &egui::Context, n: usize, dpi: f64, name: &str) -> Option<TextureHandle> {
        let sheets = self.sheets.as_mut()?;
        let png = export::Exporter::new(sheets.session.get(sheets.id)?).png(n, dpi).ok()?;
        let image = craft_image_codecs::decode(&png).ok()?;
        let (w, h) = (image.width() as usize, image.height() as usize);
        let data = image.as_u8()?;
        let picture = match image.layout().channels() as usize {
            4 => ColorImage::from_rgba_unmultiplied([w, h], data),
            3 => ColorImage::from_rgb([w, h], data),
            _ => ColorImage::from_gray([w, h], data),
        };
        Some(ctx.load_texture(name, picture, TextureOptions::LINEAR))
    }

    /// Changes to single positions of the layout: empty, another page, or upside down.
    fn edit_panel(&mut self, ui: &mut egui::Ui) {
        let side = if self.shown.is_multiple_of(2) { "front" } else { "back" };
        let sheet = (self.shown / 2 + 1) as u32;
        let open = std::mem::take(&mut self.edit_open);
        let mut header = egui::CollapsingHeader::new(format!("Change a position (sheet {sheet}, {side})"));
        if open {
            header = header.open(Some(true));
        }
        header.show(ui, |ui| {
            ui.label("Click the picture to choose a position, or type its number.");
            ui.horizontal(|ui| {
                ui.label("Position (numbered from the left, then down)");
                ui.add(egui::DragValue::new(&mut self.new_position).range(1..=99));
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.new_action, "empty".into(), "Leave empty");
                ui.selectable_value(&mut self.new_action, "page".into(), "Show page");
                ui.selectable_value(&mut self.new_action, "rotate180".into(), "Turn upside down");
            });
            if self.new_action == "page" {
                ui.horizontal(|ui| {
                    ui.label("Page");
                    ui.add(egui::DragValue::new(&mut self.new_page).range(1..=9999));
                });
            }
            ui.checkbox(&mut self.all_sheets, "Do this on every sheet, not only this one");
            if ui.button("Add this change").clicked() {
                self.draft.edits.push(Edit {
                    side: side.into(),
                    sheet: if self.all_sheets { None } else { Some(sheet) },
                    position: self.new_position,
                    action: self.new_action.clone(),
                    page: self.new_page,
                });
            }
            let mut remove = None;
            for (i, e) in self.draft.edits.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                    ui.label(e.describe());
                });
            }
            if let Some(i) = remove {
                self.draft.edits.remove(i);
            }
            if !self.draft.edits.is_empty() && ui.button("Go back to the preset (remove all changes)").clicked() {
                self.draft.edits.clear();
            }
        });
        ui.separator();
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
            return;
        }
        let Some(count) = self.sheets.as_ref().map(|s| s.count) else {
            ui.add_space(40.0);
            ui.heading("Drop a PDF here, or press Open PDF…");
            ui.label("It is laid out on press sheets as soon as it is open.");
            return;
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, View::Overview, "All sheets");
            ui.selectable_value(&mut self.view, View::Single, "One sheet");
            ui.separator();
            if self.view == View::Single {
                if ui.add_enabled(self.shown > 0, egui::Button::new("Previous")).clicked() {
                    self.shown -= 1;
                }
                ui.label(format!("{} of {}", self.shown + 1, count));
                if ui.add_enabled(self.shown + 1 < count, egui::Button::new("Next")).clicked() {
                    self.shown += 1;
                }
                ui.separator();
                if ui.button("Fit").clicked() {
                    self.zoom = 0.0;
                }
                let mut z = if self.zoom == 0.0 { 1.0 } else { self.zoom };
                if ui.add(egui::Slider::new(&mut z, 0.5..=4.0).text("zoom")).changed() {
                    self.zoom = z;
                }
            } else {
                ui.label(format!("{count} sheet sides"));
            }
        });
        ui.separator();
        if self.view == View::Single {
            self.edit_panel(ui);
        }
        match self.view {
            View::Single => {
                if self.big.as_ref().is_none_or(|(n, _)| *n != self.shown) {
                    self.big = self.draw(&ctx, self.shown, 150.0, "sheet").map(|t| (self.shown, t));
                }
                let Some((_, texture)) = &self.big else { return };
                let (id, size) = (texture.id(), texture.size_vec2());
                let room = ui.available_size();
                let fit = (room.x / size.x).min(room.y / size.y).clamp(0.02, 1.0);
                let scale = if self.zoom == 0.0 { fit } else { fit * self.zoom };
                let (cols, rows) = match self.draft.layout.as_str() {
                    "saddle_stitch" => (2, 1),
                    "sequential" | "cut_and_collate" => (self.draft.cols, self.draft.rows),
                    _ => (0, 0),
                };
                let (sw, sh, margin) = (self.draft.sheet_w as f32, self.draft.sheet_h as f32, self.draft.margin as f32);
                let mut picked = None;
                egui::ScrollArea::both().show(ui, |ui| {
                    let response = ui.add(egui::Image::new((id, size * scale)).sense(egui::Sense::click()));
                    if cols == 0 {
                        return;
                    }
                    // The cells are found by dividing the sheet inside its margin into equal parts, which is close
                    // enough to tell which one is meant.
                    let r = response.rect;
                    let inner = egui::Rect::from_min_max(
                        r.min + egui::vec2(r.width() * margin / sw, r.height() * margin / sh),
                        r.max - egui::vec2(r.width() * margin / sw, r.height() * margin / sh),
                    );
                    let (cw, ch) = (inner.width() / cols as f32, inner.height() / rows as f32);
                    if response.clicked() {
                        if let Some(p) = response.interact_pointer_pos() {
                            let (c, rw) = (
                                ((p.x - inner.min.x) / cw).floor().clamp(0.0, cols as f32 - 1.0) as u32,
                                ((p.y - inner.min.y) / ch).floor().clamp(0.0, rows as f32 - 1.0) as u32,
                            );
                            picked = Some(rw * cols + c + 1);
                        }
                    }
                    let at = self.new_position.saturating_sub(1);
                    let cell =
                        egui::Rect::from_min_size(inner.min + egui::vec2((at % cols) as f32 * cw, (at / cols) as f32 * ch), egui::vec2(cw, ch));
                    if at < cols * rows {
                        ui.painter().rect_stroke(
                            cell.shrink(2.0),
                            2.0,
                            egui::Stroke::new(3.0, egui::Color32::from_rgb(0, 140, 255)),
                            egui::StrokeKind::Inside,
                        );
                    }
                });
                if let Some(p) = picked {
                    self.new_position = p;
                    self.edit_open = true;
                }
            }
            View::Overview => {
                // A few pictures a frame, so the window stays responsive with many sheets.
                for n in (0..count).filter(|n| !self.thumbs.contains_key(n)).take(2).collect::<Vec<_>>() {
                    if let Some(t) = self.draw(&ctx, n, 40.0, &format!("thumb{n}")) {
                        self.thumbs.insert(n, t);
                    }
                    ctx.request_repaint();
                }
                let mut open = None;
                let per_row = ((ui.available_width() / 280.0).floor() as usize).max(1);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for row in (0..count).collect::<Vec<_>>().chunks(per_row) {
                        ui.horizontal_top(|ui| {
                            for &n in row {
                                ui.vertical(|ui| {
                                    match self.thumbs.get(&n) {
                                        Some(t) => {
                                            let s = t.size_vec2();
                                            let scale = (260.0 / s.x).min(1.0);
                                            if ui.add(egui::Button::image((t.id(), s * scale))).clicked() {
                                                open = Some(n);
                                            }
                                        }
                                        None => {
                                            ui.spinner();
                                        }
                                    }
                                    ui.label(if n.is_multiple_of(2) { format!("{} · front", n / 2 + 1) } else { format!("{} · back", n / 2 + 1) });
                                });
                            }
                        });
                        ui.add_space(8.0);
                    }
                });
                if let Some(n) = open {
                    self.shown = n;
                    self.view = View::Single;
                }
            }
        }
    }
}

/// A length stored in millimetres, shown in the chosen unit.
fn length(ui: &mut egui::Ui, label: &str, mm: &mut f64, inches: bool, range_mm: std::ops::RangeInclusive<f64>) {
    let k = if inches { 1.0 / 25.4 } else { 1.0 };
    let mut shown = *mm * k;
    ui.horizontal(|ui| {
        ui.label(label);
        let unit = if inches { " in" } else { " mm" };
        let speed = if inches { 0.01 } else { 0.5 };
        if ui
            .add(egui::DragValue::new(&mut shown).range(range_mm.start() * k..=range_mm.end() * k).speed(speed).max_decimals(3).suffix(unit))
            .changed()
        {
            *mm = shown / k;
        }
    });
}

fn settings(ui: &mut egui::Ui, d: &mut Draft, inches: bool) {
    egui::ComboBox::from_label("Layout").selected_text(draft::layout_name(&d.layout)).show_ui(ui, |ui| {
        for l in LAYOUTS {
            ui.selectable_value(&mut d.layout, l.to_string(), draft::layout_name(l));
        }
    });
    ui.add_space(4.0);
    ui.strong("Sheet");
    egui::ComboBox::from_label("Paper").selected_text(draft::paper_name(d.sheet_w, d.sheet_h)).show_ui(ui, |ui| {
        for (name, w, h) in PAPERS {
            if ui.selectable_label(draft::paper_name(d.sheet_w, d.sheet_h) == name, name).clicked() {
                d.sheet_w = w;
                d.sheet_h = h;
            }
        }
    });
    length(ui, "Width", &mut d.sheet_w, inches, 20.0..=5000.0);
    length(ui, "Height", &mut d.sheet_h, inches, 20.0..=5000.0);
    length(ui, "Margin", &mut d.margin, inches, 0.0..=200.0);
    if ui.button("Turn the sheet sideways").clicked() {
        std::mem::swap(&mut d.sheet_w, &mut d.sheet_h);
    }
    ui.add_space(4.0);
    let grid = d.layout == "sequential" || d.layout == "cut_and_collate";
    ui.add_enabled_ui(grid, |ui| {
        ui.horizontal(|ui| {
            ui.label("Pages across / down");
            ui.add(egui::DragValue::new(&mut d.cols).range(1..=20));
            ui.add(egui::DragValue::new(&mut d.rows).range(1..=20));
        });
    });
    ui.strong("Spacing");
    ui.checkbox(&mut d.auto_gutter, "Work out the gap between pages");
    ui.add_enabled_ui(!d.auto_gutter, |ui| length(ui, "Gap", &mut d.gutter, inches, 0.0..=200.0));
    length(ui, "Bleed", &mut d.bleed, inches, 0.0..=50.0);
    ui.add_space(4.0);
    ui.strong("Marks");
    egui::ComboBox::from_label("Crop marks").selected_text(draft::crop_name(&d.crop)).show_ui(ui, |ui| {
        for c in CROPS {
            ui.selectable_value(&mut d.crop, c.to_string(), draft::crop_name(c));
        }
    });
    ui.add_enabled_ui(d.crop != "none", |ui| {
        length(ui, "Mark offset", &mut d.crop_offset, inches, 0.0..=30.0);
        length(ui, "Mark length", &mut d.crop_length, inches, 1.0..=30.0);
    });
    let booklet = d.layout == "saddle_stitch";
    ui.add_enabled_ui(booklet, |ui| {
        ui.checkbox(&mut d.fold, "Fold marks");
        length(ui, "Creep per sheet", &mut d.creep, inches, 0.0..=10.0);
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()));
        if let Some(path) = dropped {
            self.load(path);
        }
        self.refresh();
        egui::Panel::left("settings").resizable(false).default_size(310.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Imposition Studio");
                ui.horizontal(|ui| {
                    if ui.button("Open PDF…").clicked() {
                        self.open();
                    }
                    let can_save = self.sheets.is_some();
                    if ui.add_enabled(can_save, egui::Button::new("Save imposed PDF…")).clicked() {
                        self.save();
                    }
                });
                match &self.source {
                    Some(s) => {
                        ui.label(format!("{} — {} pages", s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), s.pages))
                    }
                    None => ui.label("No file open"),
                };
                ui.label(&self.status);
                ui.separator();
                ui.strong("Pages");
                ui.horizontal(|ui| {
                    ui.label("Range");
                    ui.add(egui::TextEdit::singleline(&mut self.range).hint_text("all, or e.g. 1-8, 11").desired_width(150.0));
                });
                ui.checkbox(&mut self.reverse, "Reverse the order");
                if let Some(problem) = &self.range_problem {
                    ui.colored_label(ui.visuals().error_fg_color, problem);
                }
                ui.separator();
                ui.strong("Presets");
                egui::ComboBox::from_label("Start from").selected_text("Choose…").show_ui(ui, |ui| {
                    for (name, d) in draft::presets() {
                        if ui.selectable_label(false, name).clicked() {
                            self.draft = d;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Save preset…").clicked() {
                        self.save_preset();
                    }
                    if ui.button("Load preset…").clicked() {
                        self.load_preset();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Units");
                    ui.selectable_value(&mut self.inches, false, "mm");
                    ui.selectable_value(&mut self.inches, true, "inches");
                });
                settings(ui, &mut self.draft, self.inches);
            });
        });
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Ok(text) = serde_json::to_string(&Remembered { draft: self.draft.clone(), inches: self.inches }) {
            storage.set_string("settings", text);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 820.0]).with_title("Imposition Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "Imposition Studio",
        options,
        Box::new(|cc| {
            let saved = cc.storage.and_then(|s| s.get_string("settings")).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            let mut app = App::new(saved);
            // A file given on the command line (or "Open with") is opened at once.
            if let Some(path) = std::env::args_os().nth(1) {
                app.load(PathBuf::from(path));
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blank A4 document of `pages` pages.
    fn pdf(pages: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: String| {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
        };
        obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
        obj(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {pages} /MediaBox [0 0 595 842] >>", kids.join(" ")));
        for _ in 0..pages {
            obj(&mut out, "<< /Type /Page /Parent 2 0 R >>".into());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
        for o in &offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
        out
    }

    fn app_with(pages: usize) -> App {
        let mut app = App::new(Remembered::default());
        app.source = Some(Source { path: PathBuf::from("test.pdf"), bytes: Arc::new(pdf(pages)), pages });
        app
    }

    #[test]
    fn a_page_range_shortens_the_job_and_a_bad_one_keeps_the_last_sheets() {
        let mut app = app_with(12);
        app.refresh();
        let all = app.sheets.as_ref().map(|s| s.count);
        app.range = "1-8".into();
        app.refresh();
        let some = app.sheets.as_ref().map(|s| s.count);
        assert!(some < all, "{some:?} vs {all:?}");
        app.range = "1-99".into();
        app.refresh();
        assert!(app.range_problem.is_some());
        assert_eq!(app.sheets.as_ref().map(|s| s.count), some, "the sheets already made stay");
    }

    #[test]
    fn a_change_to_a_position_does_not_break_the_sheets() {
        let mut app = app_with(8);
        app.draft.edits.push(Edit { side: "front".into(), sheet: Some(1), position: 2, action: "empty".into(), page: 1 });
        app.refresh();
        assert!(app.problem.is_none() && app.sheets.is_some(), "{:?}", app.problem);
    }

    #[test]
    fn a_booklet_of_ten_pages_is_made_up_to_a_whole_number_of_sheets() {
        let mut app = app_with(10);
        app.refresh();
        assert!(app.problem.is_none(), "{:?}", app.problem);
        assert_eq!(app.sheets.as_ref().map(|s| s.count), Some(6), "ten pages need twelve places, three sheets, six sides");
    }
}
