#![cfg_attr(windows, windows_subsystem = "windows")]
//! Imposition Studio: open a PDF, choose how it lies on the press sheet, look at the sheets, save them.

mod draft;
mod hot;
mod look;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use draft::{CROPS, Draft, Edit, LAYOUTS, PAPERS};
use egui::{ColorImage, RichText, TextureHandle, TextureOptions};
use look::{ACCENT, MARKS, MUTED, SOFT};
use pdfcraft_engine::{DocId, Session, export};

/// A PDF that is open: where it came from and its bytes.
struct Source {
    path: PathBuf,
    bytes: Arc<Vec<u8>>,
    pages: usize,
    /// The largest page, in millimetres.
    page_mm: (f64, f64),
    /// The print standard the file says it follows.
    pdfx: pdfcraft_prepress::PdfxStatus,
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

/// The sections of the settings, in the rail on the left.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Layout,
    Sheet,
    Pages,
    Marks,
    Elements,
    Output,
}

/// What is remembered between runs.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Remembered {
    draft: Draft,
    inches: bool,
    #[serde(default)]
    watch_in: Option<PathBuf>,
    #[serde(default)]
    watch_out: Option<PathBuf>,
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
    /// How many pages the job has after the range.
    job_pages: usize,
    /// The change being set up on the Pages tab.
    new_position: u32,
    new_action: String,
    new_page: u32,
    all_sheets: bool,
    tab: Tab,
    /// Whether the start screen is still showing.
    starting: bool,
    view: View,
    /// The side of the sheets being looked at, counted from 0 (front of sheet 1, back of sheet 1, ...).
    shown: usize,
    /// 0 = fit the window; otherwise a multiple of the fitted size.
    zoom: f32,
    big: Option<(usize, TextureHandle)>,
    thumbs: HashMap<usize, TextureHandle>,
    status: String,
    /// The watched folder: where files arrive, where the sheets go, whether it is on, and what it did lately.
    watch_in: Option<PathBuf>,
    watch_out: Option<PathBuf>,
    watching: bool,
    watch_said: Vec<String>,
    watch_last: std::time::Instant,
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
            job_pages: 0,
            new_position: 1,
            new_action: "empty".into(),
            new_page: 1,
            all_sheets: false,
            tab: Tab::Layout,
            starting: true,
            view: View::Single,
            shown: 0,
            zoom: 0.0,
            big: None,
            thumbs: HashMap::new(),
            status: String::new(),
            watch_in: saved.watch_in,
            watch_out: saved.watch_out,
            watching: false,
            watch_said: Vec::new(),
            watch_last: std::time::Instant::now(),
        }
    }

    /// Looks at the watched folder every couple of seconds while it is on.
    fn watch_step(&mut self, ctx: &egui::Context) {
        if !self.watching {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
        if self.watch_last.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        self.watch_last = std::time::Instant::now();
        let (Some(incoming), Some(finished)) = (self.watch_in.clone(), self.watch_out.clone()) else { return };
        let said = hot::process_folder(&incoming, &finished, &self.draft.template_json(), std::time::Duration::from_secs(2));
        self.watch_said.extend(said);
        let keep = self.watch_said.len().saturating_sub(8);
        self.watch_said.drain(..keep);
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
                        let page_mm = pdfcraft_prepress::largest_page_mm(bytes.clone()).unwrap_or((210.0, 297.0));
                        let pdfx = pdfcraft_prepress::pdfx_status(bytes.clone());
                        self.source = Some(Source { path, bytes, pages, page_mm, pdfx });
                        self.made_with = None;
                        self.problem = None;
                        self.starting = false;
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
        self.job_pages = pages.len();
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

    /// The size of the result, for the box under the layout settings.
    fn result_line(&self) -> Option<String> {
        let sheets = self.sheets.as_ref()?;
        let n = sheets.count.div_ceil(2);
        let mut line = format!("{n} sheets · {} sides", sheets.count);
        if self.draft.layout == "saddle_stitch" {
            line += &format!(" · {} blanks", (n * 4).saturating_sub(self.job_pages));
        }
        Some(line)
    }

    fn file_name(&self) -> String {
        self.source.as_ref().and_then(|s| s.path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::new().fill(look::BAR).inner_margin(egui::Margin::symmetric(20, 12)).stroke(egui::Stroke::new(1.0, look::LINE));
        egui::Panel::top("top").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Imposition Studio").size(18.0).strong());
                if let Some(source) = &self.source {
                    egui::Frame::new()
                        .fill(look::RAISED)
                        .stroke(egui::Stroke::new(1.0, look::LINE))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(self.file_name()).monospace().size(13.0));
                            ui.label(RichText::new(format!("{} pp", source.pages)).size(12.0).color(MUTED));
                        });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if look::primary(ui, self.sheets.is_some(), "Export imposed PDF…").clicked() {
                        self.save();
                    }
                    if look::quiet(ui, true, "Save template…").clicked() {
                        self.save_preset();
                    }
                    if look::quiet(ui, true, "Open PDF…").clicked() {
                        self.open();
                    }
                });
            });
        });
    }

    fn rail(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::new().fill(look::BAR).inner_margin(egui::Margin::symmetric(12, 16)).stroke(egui::Stroke::new(1.0, look::LINE));
        egui::Panel::left("rail").frame(frame).resizable(false).default_size(176.0).show(ui, |ui| {
            ui.label(RichText::new("JOB SETUP").size(11.0).color(MUTED));
            for (tab, name) in [
                (Tab::Layout, "Layout"),
                (Tab::Sheet, "Sheet"),
                (Tab::Pages, "Pages"),
                (Tab::Marks, "Marks and bleed"),
                (Tab::Elements, "Elements"),
                (Tab::Output, "Output"),
            ] {
                if look::tab(ui, self.tab == tab, name).clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    fn parameters(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::new().fill(look::PANEL).inner_margin(egui::Margin::same(20)).stroke(egui::Stroke::new(1.0, look::LINE));
        egui::Panel::left("parameters").frame(frame).resizable(false).default_size(330.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Layout => self.layout_tab(ui),
                Tab::Sheet => self.sheet_tab(ui),
                Tab::Pages => self.pages_tab(ui),
                Tab::Marks => self.marks_tab(ui),
                Tab::Elements => elements_tab(ui, &mut self.draft),
                Tab::Output => self.output_tab(ui),
            });
        });
    }

    fn layout_tab(&mut self, ui: &mut egui::Ui) {
        look::heading(ui, "Layout");
        look::caption(ui, "Imposition type");
        let w = (ui.available_width() - 8.0) / 2.0;
        egui::Grid::new("types").num_columns(2).spacing([8.0, 8.0]).show(ui, |ui| {
            for (i, l) in LAYOUTS.iter().enumerate() {
                if look::choice(ui, self.draft.layout == *l, draft::layout_name(l), w).clicked() {
                    self.draft.layout = l.to_string();
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        let d = &mut self.draft;
        let grid = d.layout == "sequential" || d.layout == "cut_and_collate";
        ui.add_enabled_ui(grid, |ui| {
            look::caption(ui, "Pages across and down");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.cols).range(1..=20));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut d.rows).range(1..=20));
            });
        });
        ui.add_space(6.0);
        look::caption(ui, "Where the pages sit on the sheet");
        ui.add_enabled_ui(d.layout != "saddle_stitch", |ui| {
            egui::Grid::new("align").spacing([6.0, 6.0]).show(ui, |ui| {
                for v in 0..3u8 {
                    for h in 0..3u8 {
                        let name = ["top", "middle", "bottom"][usize::from(v)];
                        let side = ["left", "centre", "right"][usize::from(h)];
                        let on = d.align_h == h && d.align_v == v;
                        let r = look::choice(ui, on, "", 44.0).on_hover_text(format!("{name} {side}"));
                        if r.clicked() {
                            (d.align_h, d.align_v) = (h, v);
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if d.layout == "saddle_stitch" {
            look::caption(ui, "A booklet is always centred on the fold.");
        }
        ui.horizontal(|ui| {
            ui.label("Turn every page");
            for (deg, name) in [(0u32, "No"), (90, "Right"), (180, "Upside down"), (270, "Left")] {
                ui.selectable_value(&mut d.rotate, deg, name);
            }
        });
        ui.add_space(6.0);
        ui.checkbox(&mut d.auto_gutter, "Work out the gap between pages");
        ui.add_enabled_ui(!d.auto_gutter, |ui| {
            length(ui, if d.gap_down_apart { "Gap across" } else { "Gap" }, &mut d.gutter, self.inches, 0.0..=200.0);
            ui.checkbox(&mut d.gap_down_apart, "A different gap between rows");
            if d.gap_down_apart {
                length(ui, "Gap down", &mut d.gap_down, self.inches, 0.0..=200.0);
            }
        });
        ui.add_enabled_ui(d.layout == "saddle_stitch", |ui| length(ui, "Creep per sheet", &mut d.creep, self.inches, 0.0..=10.0));
        ui.add_enabled_ui(d.layout == "saddle_stitch", |ui| {
            ui.horizontal(|ui| {
                ui.label("Pages per section");
                ui.add(
                    egui::DragValue::new(&mut d.section_pages)
                        .range(0..=64)
                        .speed(4.0)
                        .custom_formatter(|n, _| if n < 4.0 { "whole book".to_owned() } else { format!("{n:.0}") }),
                );
            });
        });
        if d.layout == "saddle_stitch" && d.section_pages >= 4 {
            look::caption(ui, "For a perfect-bound book: each section is folded on its own, and creep restarts in each.");
        }
        ui.add_space(12.0);
        egui::Frame::new().fill(look::BAR).stroke(egui::Stroke::new(1.0, look::LINE)).corner_radius(8).inner_margin(egui::Margin::same(12)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                look::caption(ui, "Result");
                ui.label(RichText::new(self.result_line().unwrap_or_else(|| "Open a PDF to see the result".into())).monospace().size(13.0));
            },
        );
    }

    fn sheet_tab(&mut self, ui: &mut egui::Ui) {
        look::heading(ui, "Sheet");
        let d = &mut self.draft;
        look::caption(ui, "Paper");
        egui::ComboBox::from_id_salt("paper").selected_text(draft::paper_name(d.sheet_w, d.sheet_h)).width(ui.available_width()).show_ui(ui, |ui| {
            for (name, w, h) in PAPERS {
                if ui.selectable_label(draft::paper_name(d.sheet_w, d.sheet_h) == name, name).clicked() {
                    d.sheet_w = w;
                    d.sheet_h = h;
                }
            }
        });
        length(ui, "Width", &mut d.sheet_w, self.inches, 20.0..=5000.0);
        length(ui, "Height", &mut d.sheet_h, self.inches, 20.0..=5000.0);
        length(ui, "Margin", &mut d.margin, self.inches, 0.0..=200.0);
        if look::quiet(ui, true, "Turn the sheet sideways").clicked() {
            std::mem::swap(&mut d.sheet_w, &mut d.sheet_h);
        }
        ui.add_space(8.0);
        look::caption(ui, "Units");
        ui.horizontal(|ui| {
            if look::choice(ui, !self.inches, "mm", 70.0).clicked() {
                self.inches = false;
            }
            if look::choice(ui, self.inches, "inches", 70.0).clicked() {
                self.inches = true;
            }
        });
    }

    fn pages_tab(&mut self, ui: &mut egui::Ui) {
        look::heading(ui, "Pages");
        look::caption(ui, "Which pages (blank for all, or like 7,8,10-12)");
        ui.add(egui::TextEdit::singleline(&mut self.range).hint_text("all").desired_width(ui.available_width()));
        ui.checkbox(&mut self.reverse, "Reverse the order");
        ui.checkbox(&mut self.draft.keep_annotations, "Print comments and form fields");
        ui.add_space(6.0);
        look::caption(ui, "If the pages are not all one size");
        for (key, name) in [("scale", "Shrink each to fit its place"), ("centre", "Centre each at its own size"), ("refuse", "Stop and tell me")] {
            if look::choice(ui, self.draft.mixed_sizes == key, name, ui.available_width()).clicked() {
                self.draft.mixed_sizes = key.to_owned();
            }
        }
        ui.add_space(6.0);
        if let Some(problem) = &self.range_problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(10.0);
        look::heading(ui, "Change a position");
        let side = if self.shown.is_multiple_of(2) { "front" } else { "back" };
        let sheet = (self.shown / 2 + 1) as u32;
        look::caption(ui, &format!("Click a page on the sheet to choose it. Now: sheet {sheet}, {side}."));
        ui.horizontal(|ui| {
            ui.label("Position");
            ui.add(egui::DragValue::new(&mut self.new_position).range(1..=99));
        });
        ui.horizontal_wrapped(|ui| {
            for (id, name) in [("empty", "Leave empty"), ("page", "Show page"), ("rotate180", "Upside down")] {
                if look::choice(ui, self.new_action == id, name, 0.0).clicked() {
                    self.new_action = id.into();
                }
            }
        });
        if self.new_action == "page" {
            ui.horizontal(|ui| {
                ui.label("Page");
                ui.add(egui::DragValue::new(&mut self.new_page).range(1..=9999));
            });
        }
        ui.checkbox(&mut self.all_sheets, "On every sheet, not only this one");
        if look::quiet(ui, true, "Add this change").clicked() {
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
                ui.label(RichText::new(e.describe()).size(12.0).color(SOFT));
            });
        }
        if let Some(i) = remove {
            self.draft.edits.remove(i);
        }
        if !self.draft.edits.is_empty() && look::quiet(ui, true, "Remove all changes").clicked() {
            self.draft.edits.clear();
        }
    }

    fn marks_tab(&mut self, ui: &mut egui::Ui) {
        look::heading(ui, "Marks and bleed");
        let d = &mut self.draft;
        look::caption(ui, "Crop marks");
        for c in CROPS {
            if look::choice(ui, d.crop == c, draft::crop_name(c), ui.available_width()).clicked() {
                d.crop = c.to_string();
            }
        }
        ui.add_enabled_ui(d.crop != "none", |ui| {
            length(ui, "Mark offset", &mut d.crop_offset, self.inches, 0.0..=30.0);
            length(ui, "Mark length", &mut d.crop_length, self.inches, 1.0..=30.0);
        });
        ui.add_enabled_ui(d.layout == "saddle_stitch", |ui| ui.checkbox(&mut d.fold, "Fold marks"));
        ui.horizontal(|ui| {
            ui.label("Mark colour");
            ui.color_edit_button_rgb(&mut d.mark_color);
            if ui.small_button("Black").clicked() {
                d.mark_color = [0.0, 0.0, 0.0];
            }
        });
        ui.horizontal(|ui| {
            ui.label("Mark weight");
            ui.add(egui::DragValue::new(&mut d.mark_weight).range(0.1..=4.0).speed(0.05).max_decimals(2).suffix(" pt"));
        });
        ui.add_enabled_ui(d.layout == "saddle_stitch", |ui| {
            ui.horizontal(|ui| {
                ui.label("Marks on");
                for (key, name) in [("both", "Both sides"), ("front", "Front only"), ("back", "Back only")] {
                    ui.selectable_value(&mut d.mark_sides, key.to_owned(), name);
                }
            });
        });
        ui.add_space(6.0);
        length(ui, "Bleed", &mut d.bleed, self.inches, 0.0..=50.0);
    }

    fn output_tab(&mut self, ui: &mut egui::Ui) {
        look::heading(ui, "Output");
        if look::primary(ui, self.sheets.is_some(), "Export imposed PDF…").clicked() {
            self.save();
        }
        ui.add_space(8.0);
        look::caption(ui, "Watched folder: files that arrive are imposed with these settings");
        let same = self.watch_in.is_some() && self.watch_in == self.watch_out;
        for (label, slot) in [("Incoming folder…", 0), ("Finished folder…", 1)] {
            if look::quiet(ui, !self.watching, label).clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                if slot == 0 {
                    self.watch_in = Some(dir);
                } else {
                    self.watch_out = Some(dir);
                }
            }
            let shown = if slot == 0 { &self.watch_in } else { &self.watch_out };
            look::caption(ui, &shown.as_ref().map_or_else(|| "Not chosen".to_owned(), |p| p.display().to_string()));
        }
        if same {
            look::caption(ui, "The two folders must be different.");
            self.watching = false;
        }
        let ready = self.watch_in.is_some() && self.watch_out.is_some() && !same;
        ui.add_enabled_ui(ready, |ui| ui.checkbox(&mut self.watching, "Watching"));
        if self.watching {
            look::caption(ui, "Done files move to Done inside the incoming folder; ones that fail move to Problems with a note.");
        }
        for line in self.watch_said.iter().rev() {
            look::caption(ui, line);
        }
        if let Some(source) = &self.source {
            ui.add_space(8.0);
            look::caption(ui, "Print standard declared by the file");
            match (&source.pdfx.version, &source.pdfx.output_condition) {
                (None, None) => {
                    ui.label("None declared");
                }
                (v, c) => {
                    ui.label(v.as_deref().unwrap_or("No PDF/X version"));
                    if let Some(c) = c {
                        ui.label(format!("Output condition: {c}"));
                    }
                    look::caption(ui, "The sheets keep the output condition. They are not checked against the standard again.");
                }
            }
        }
        ui.add_space(8.0);
        look::caption(ui, "Start from a ready-made setup");
        for (name, d) in draft::presets() {
            if look::choice(ui, false, name, ui.available_width()).clicked() {
                self.draft = d;
            }
        }
        ui.add_space(8.0);
        look::caption(ui, "Your own setups");
        ui.horizontal(|ui| {
            if look::quiet(ui, true, "Save template…").clicked() {
                self.save_preset();
            }
            if look::quiet(ui, true, "Load template…").clicked() {
                self.load_preset();
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(&self.status).size(12.0).color(MUTED));
    }

    /// The start screen: pick what is being printed, or drop a PDF.
    fn quick_start(&mut self, ui: &mut egui::Ui) {
        let cards = [
            ("Booklet", "Folded and stitched, with creep and fold marks. Pages are made up to a multiple of 4.", 0),
            ("Pages across the sheet", "Several pages in order on each sheet, with crop marks.", 2),
            ("Cut and stack", "Pages laid out so the cut stacks stay in order.", 3),
            ("Cards and labels", "One page repeated to fill the sheet, with bleed and crop marks.", 4),
        ];
        let mut chosen = None;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(look::GROUND)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    ui.label(RichText::new("Imposition Studio").size(14.0).color(ACCENT));
                    ui.label(RichText::new("What are you printing?").size(40.0).strong());
                    ui.label(
                        RichText::new("Pick a starting point. Everything stays editable in the workspace, and you can save it as a template.")
                            .size(16.0)
                            .color(MUTED),
                    );
                    ui.add_space(24.0);
                    ui.horizontal_wrapped(|ui| {
                        let room = ui.available_width();
                        ui.add_space(((room - (cards.len() as f32 * 252.0)) / 2.0).max(0.0));
                        for (title, text, preset) in cards {
                            let r = egui::Frame::new()
                                .fill(look::PANEL)
                                .stroke(egui::Stroke::new(1.0, look::EDGE))
                                .corner_radius(12)
                                .inner_margin(egui::Margin::same(20))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(210.0);
                                        ui.set_min_height(130.0);
                                        ui.label(RichText::new(title).size(20.0).strong().color(look::TEXT));
                                        ui.label(RichText::new(text).size(14.0).color(SOFT));
                                    });
                                });
                            if r.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                chosen = Some(preset);
                            }
                        }
                    });
                    ui.add_space(24.0);
                    egui::Frame::new()
                        .fill(look::BAR)
                        .stroke(egui::Stroke::new(1.0, look::EDGE))
                        .corner_radius(12)
                        .inner_margin(egui::Margin::same(20))
                        .show(ui, |ui| {
                            ui.set_width(1000.0_f32.min(ui.available_width()));
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Drop a PDF here").size(18.0).strong());
                                    look::caption(ui, "Or choose one. It is laid out on press sheets as soon as it opens.");
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if look::primary(ui, true, "Choose PDF").clicked() {
                                        self.open();
                                    }
                                });
                            });
                        });
                    if !self.status.is_empty() {
                        ui.label(RichText::new(&self.status).color(MUTED));
                    }
                });
            });
        });
        if let Some(i) = chosen {
            if let Some((_, d)) = draft::presets().into_iter().nth(i) {
                self.draft = d;
            }
            self.starting = false;
        }
    }

    /// Draws side `n` of the sheets at `dpi`.
    fn side_label(&self, count: usize) -> String {
        let sheet = self.shown / 2 + 1;
        format!("Sheet {sheet} of {} · {} × {} mm", count.div_ceil(2), self.draft.sheet_w.round(), self.draft.sheet_h.round())
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
            return;
        }
        let Some(count) = self.sheets.as_ref().map(|s| s.count) else {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Drop a PDF here, or press Open PDF…").size(22.0).strong());
                ui.label(RichText::new("It is laid out on press sheets as soon as it is open.").color(MUTED));
            });
            return;
        };
        ui.horizontal(|ui| {
            let front = self.shown.is_multiple_of(2);
            if look::choice(ui, front, "Front", 70.0).clicked() && !front {
                self.shown -= 1;
            }
            if look::choice(ui, !front, "Back", 70.0).clicked() && front && self.shown + 1 < count {
                self.shown += 1;
            }
            ui.label(RichText::new(self.side_label(count)).monospace().size(13.0).color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if look::choice(ui, self.view == View::Overview, "All sides", 0.0).clicked() {
                    self.view = View::Overview;
                }
                if look::choice(ui, self.view == View::Single, "One sheet", 0.0).clicked() {
                    self.view = View::Single;
                }
            });
        });
        ui.add_space(4.0);
        match self.view {
            View::Single => self.single(ui, &ctx),
            View::Overview => self.overview(ui, &ctx, count),
        }
    }

    fn single(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.big.as_ref().is_none_or(|(n, _)| *n != self.shown) {
            self.big = self.draw(ctx, self.shown, 150.0, "sheet").map(|t| (self.shown, t));
        }
        let Some((_, texture)) = &self.big else { return };
        let (id, size) = (texture.id(), texture.size_vec2());
        let room = ui.available_size();
        let fit = (room.x / size.x).min(room.y / size.y).clamp(0.02, 1.0);
        let scale = if self.zoom == 0.0 { fit } else { fit * self.zoom };
        let cells = match (&self.source, pdfcraft_prepress::template::Template::from_json(&self.draft.template_json())) {
            (Some(source), Ok(t)) => pdfcraft_prepress::cell_rects(&t, source.page_mm),
            _ => Vec::new(),
        };
        let (sw, sh) = (self.draft.sheet_w as f32, self.draft.sheet_h as f32);
        let mut picked = None;
        egui::ScrollArea::both().show(ui, |ui| {
            let response = ui.add(egui::Image::new((id, size * scale)).sense(egui::Sense::click()));
            if cells.is_empty() {
                return;
            }
            // Each position's box on the picture; the sheet's bottom edge is where the engine's y starts.
            let r = response.rect;
            let boxes: Vec<egui::Rect> = cells
                .iter()
                .map(|c| {
                    let (x, y, w, h) = (c.x as f32, c.y as f32, c.w as f32, c.h as f32);
                    egui::Rect::from_min_size(
                        r.min + egui::vec2(r.width() * x / sw, r.height() * (sh - y - h) / sh),
                        egui::vec2(r.width() * w / sw, r.height() * h / sh),
                    )
                })
                .collect();
            if let Some(p) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                // The box under the click, or the nearest one when it lands between them.
                let near = |b: &egui::Rect| b.center().distance(p);
                let hit = boxes
                    .iter()
                    .position(|b| b.contains(p))
                    .or_else(|| boxes.iter().enumerate().min_by(|a, b| near(a.1).total_cmp(&near(b.1))).map(|(i, _)| i));
                picked = hit.map(|i| i as u32 + 1);
            }
            if let (Tab::Pages, Some(cell)) = (self.tab, boxes.get(self.new_position.saturating_sub(1) as usize)) {
                ui.painter().rect_stroke(cell.shrink(2.0), 2.0, egui::Stroke::new(3.0, MARKS), egui::StrokeKind::Inside);
            }
        });
        if let Some(p) = picked {
            self.new_position = p;
            self.tab = Tab::Pages;
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, count: usize) {
        // A few pictures a frame, so the window stays responsive with many sheets.
        for n in (0..count).filter(|n| !self.thumbs.contains_key(n)).take(2).collect::<Vec<_>>() {
            if let Some(t) = self.draw(ctx, n, 40.0, &format!("thumb{n}")) {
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
                            ui.label(
                                RichText::new(if n.is_multiple_of(2) { format!("{} · front", n / 2 + 1) } else { format!("{} · back", n / 2 + 1) })
                                    .size(12.0)
                                    .color(MUTED),
                            );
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

    /// The strip of sheets under the picture.
    fn strip(&mut self, ui: &mut egui::Ui) {
        let Some(count) = self.sheets.as_ref().map(|s| s.count) else { return };
        if self.view != View::Single {
            return;
        }
        let frame = egui::Frame::new().fill(look::GROUND).inner_margin(egui::Margin::symmetric(20, 10));
        egui::Panel::bottom("strip").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                if look::quiet(ui, true, "Fit").clicked() {
                    self.zoom = 0.0;
                }
                let mut z = if self.zoom == 0.0 { 1.0 } else { self.zoom };
                if ui.add(egui::Slider::new(&mut z, 0.5..=4.0).show_value(false)).changed() {
                    self.zoom = z;
                }
                ui.separator();
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for sheet in 0..count.div_ceil(2) {
                            if look::choice(ui, self.shown / 2 == sheet, &format!("Sheet {}", sheet + 1), 88.0).clicked() {
                                self.shown = (sheet * 2 + self.shown % 2).min(count - 1);
                            }
                        }
                    });
                });
            });
        });
    }
}

/// What the Elements section will hold; none of it is built yet, and it says so.
fn elements_tab(ui: &mut egui::Ui, d: &mut draft::Draft) {
    look::heading(ui, "Elements");
    look::caption(ui, "Text stuck onto every page, or onto every sheet");
    for (name, s) in draft::stuck_examples() {
        if look::quiet(ui, true, &format!("Add: {name}")).clicked() {
            d.stuck.push(s);
        }
    }
    look::caption(ui, "In the text, {page} {sheet} {sheets} {side} and {counter} are filled in for you.");
    let booklet = d.layout == "saddle_stitch";
    let mut remove = None;
    for (i, s) in d.stuck.iter_mut().enumerate() {
        ui.add_space(8.0);
        ui.push_id(i, |ui| {
            egui::Frame::new().fill(look::BAR).stroke(egui::Stroke::new(1.0, look::LINE)).corner_radius(8).inner_margin(egui::Margin::same(10)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::TextEdit::singleline(&mut s.text).hint_text("Text").desired_width(ui.available_width()));
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut s.scope, "page".to_owned(), "On every page");
                        ui.selectable_value(&mut s.scope, "sheet".to_owned(), "On every sheet");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Across");
                        for (v, name) in [(0u8, "Left"), (1, "Middle"), (2, "Right")] {
                            ui.selectable_value(&mut s.at_h, v, name);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Down");
                        for (v, name) in [(0u8, "Top"), (1, "Middle"), (2, "Bottom")] {
                            ui.selectable_value(&mut s.at_v, v, name);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Size");
                        ui.add(egui::DragValue::new(&mut s.size).range(4.0..=72.0).suffix(" pt"));
                        ui.label("Starts at");
                        ui.add(egui::DragValue::new(&mut s.start).range(0..=999_999_999));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Prefix");
                        ui.add(egui::TextEdit::singleline(&mut s.prefix).desired_width(70.0));
                        ui.label("Digits");
                        ui.add(egui::DragValue::new(&mut s.digits).range(0..=12));
                    });
                    if booklet {
                        ui.horizontal(|ui| {
                            ui.label("On");
                            for (key, name) in [("both", "Both sides"), ("front", "Front"), ("back", "Back")] {
                                ui.selectable_value(&mut s.sides, key.to_owned(), name);
                            }
                        });
                    }
                    if look::quiet(ui, true, "Remove").clicked() {
                        remove = Some(i);
                    }
                },
            );
        });
    }
    if let Some(i) = remove {
        d.stuck.remove(i);
    }
    ui.add_space(8.0);
    look::caption(ui, "Not available yet: colour bars, registration marks, data from a spreadsheet.");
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()));
        if let Some(path) = dropped {
            self.load(path);
        }
        self.refresh();
        self.watch_step(ui.ctx());
        if self.starting && self.source.is_none() {
            self.quick_start(ui);
            return;
        }
        self.top_bar(ui);
        self.rail(ui);
        self.parameters(ui);
        self.strip(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(look::GROUND).inner_margin(egui::Margin::same(20)))
            .show(ui, |ui| self.preview(ui));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Ok(text) = serde_json::to_string(&Remembered {
            draft: self.draft.clone(),
            inches: self.inches,
            watch_in: self.watch_in.clone(),
            watch_out: self.watch_out.clone(),
        }) {
            storage.set_string("settings", text);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1360.0, 860.0]).with_title("Imposition Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "Imposition Studio",
        options,
        Box::new(|cc| {
            look::apply(&cc.egui_ctx);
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
        app.source =
            Some(Source { path: PathBuf::from("test.pdf"), bytes: Arc::new(pdf(pages)), pages, page_mm: (210.0, 297.0), pdfx: Default::default() });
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
