//! Print production ▸ Impose for press: lays the document out on press sheets (a booklet folded from sheets, a
//! grid of pages, pages cut and stacked, or one page repeated), with marks, gutter and creep. The sheets open as a
//! new, unsaved document; the open document is not changed.

use std::sync::Arc;

use craft::ui::contract::Bind;
use craft::ui::dialog::dialog_id;
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind};
use craft::ui::runtime::env::Label;
use serde_json::json;

use crate::PdfCraftApp;
use crate::pageboxes::unit_kind;
use crate::units::Unit;

/// The dialog's key.
const KEY: &str = "prepress.impose";

/// Points to a millimetre: the template speaks millimetres, the draft keeps points like the rest of the app.
const PT_PER_MM: f64 = 72.0 / 25.4;

/// The layouts offered, by the name a template gives them.
const LAYOUTS: [&str; 4] = ["saddle_stitch", "sequential", "cut_and_collate", "step_repeat"];
/// The crop mark choices, by the name a template gives them.
const CROPS: [&str; 3] = ["none", "outside", "every_page"];

fn layout_name(id: &str) -> Label {
    match id {
        "saddle_stitch" => tl!("Booklet (folded and stitched)"),
        "sequential" => tl!("Pages in order across the sheet"),
        "cut_and_collate" => tl!("Cut and stack"),
        _ => tl!("One page repeated"),
    }
    .into()
}

fn crop_name(id: &str) -> Label {
    match id {
        "none" => tl!("No crop marks"),
        "outside" => tl!("Around the block of pages"),
        _ => tl!("Around every page"),
    }
    .into()
}

/// What the dialog holds between openings, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct ImposeDraft {
    pub layout: String,
    pub sheet_w: f64,
    pub sheet_h: f64,
    pub cols: u32,
    pub rows: u32,
    pub auto_gutter: bool,
    pub gutter: f64,
    pub crop: String,
    pub fold: bool,
    pub creep: f64,
    pub bleed: f64,
}

impl Default for ImposeDraft {
    fn default() -> Self {
        // A common 450 x 320 mm press sheet.
        Self {
            layout: "saddle_stitch".into(),
            sheet_w: 450.0 * PT_PER_MM,
            sheet_h: 320.0 * PT_PER_MM,
            cols: 2,
            rows: 1,
            auto_gutter: true,
            gutter: 0.0,
            crop: "outside".into(),
            fold: true,
            creep: 0.0,
            bleed: 0.0,
        }
    }
}

impl ImposeDraft {
    /// The prepress template (JSON, millimetres) this draft describes.
    pub fn template_json(&self) -> String {
        let mm = |pt: f64| pt / PT_PER_MM;
        let saddle = self.layout == "saddle_stitch";
        json!({
            "version": 1,
            "sheet": { "size": [mm(self.sheet_w), mm(self.sheet_h)], "margin": 10 },
            "layout": { "kind": self.layout, "cols": self.cols, "rows": self.rows },
            "gutter": if self.auto_gutter { json!("auto") } else { json!(mm(self.gutter)) },
            "marks": { "crop": self.crop, "offset": 3, "length": 5, "fold": saddle && self.fold },
            "bleed": { "size": mm(self.bleed) },
            "creep": { "per_sheet": if saddle { mm(self.creep) } else { 0.0 } },
        })
        .to_string()
    }

    /// Takes the dialog's values; lengths are shown in a unit of `per_point` units per point.
    fn read(&mut self, f: &DialogFields, per_point: f64) {
        if let Some(l) = f.text("layout").filter(|l| LAYOUTS.contains(l)) {
            self.layout = l.to_string();
        }
        if let Some(c) = f.text("crop").filter(|c| CROPS.contains(c)) {
            self.crop = c.to_string();
        }
        let points = |key: &str, old: f64| f.number(key).map_or(old, |v| v / per_point);
        self.sheet_w = points("sheet_w", self.sheet_w);
        self.sheet_h = points("sheet_h", self.sheet_h);
        self.gutter = points("gutter", self.gutter);
        self.creep = points("creep", self.creep);
        self.bleed = points("bleed", self.bleed);
        self.cols = f.int("cols").and_then(|v| u32::try_from(v).ok()).unwrap_or(self.cols).max(1);
        self.rows = f.int("rows").and_then(|v| u32::try_from(v).ok()).unwrap_or(self.rows).max(1);
        self.auto_gutter = f.bool("auto_gutter").unwrap_or(self.auto_gutter);
        self.fold = f.bool("fold").unwrap_or(self.fold);
    }

    /// Puts the values into the dialog's rows; the inverse of [`Self::read`].
    fn write(&self, f: &mut DialogFields, per_point: f64) {
        f.set("layout", self.layout.as_str());
        f.set("crop", self.crop.as_str());
        f.set("sheet_w", self.sheet_w * per_point);
        f.set("sheet_h", self.sheet_h * per_point);
        f.set("gutter", self.gutter * per_point);
        f.set("creep", self.creep * per_point);
        f.set("bleed", self.bleed * per_point);
        f.set("cols", i64::from(self.cols));
        f.set("rows", i64::from(self.rows));
        f.set("auto_gutter", self.auto_gutter);
        f.set("fold", self.fold);
    }
}

/// The rows of the dialog, with lengths in `unit`.
fn params(unit: Unit) -> Vec<Param> {
    let d = ImposeDraft::default();
    let k = unit.per_point();
    let kind = unit_kind(unit);
    let length = |key: &str, label: &'static str, default: f64, lo: f64, hi: f64, step: f64| {
        Param::number(key, label, default * k, step * PT_PER_MM * k, 2).bounds(Some(lo * PT_PER_MM * k), Some(hi * PT_PER_MM * k)).unit(kind)
    };
    let grid = ["sequential", "cut_and_collate"];
    vec![
        Param::new("layout", tl!("Layout"), ParamKind::choice(LAYOUTS.iter().map(|&l| (l.to_string(), layout_name(l))).collect(), Some(d.layout.clone()))),
        length("sheet_w", tl!("Sheet width"), d.sheet_w, 20.0, 5000.0, 1.0),
        length("sheet_h", tl!("Sheet height"), d.sheet_h, 20.0, 5000.0, 1.0).beside_previous(),
        Param::new("cols", tl!("Pages across"), ParamKind::int(Some(1), Some(20), 2)).enabled_when_in("layout", grid),
        Param::new("rows", tl!("Pages down"), ParamKind::int(Some(1), Some(20), 1)).enabled_when_in("layout", grid).beside_previous(),
        Param::new("auto_gutter", tl!("Work out the gap between pages"), ParamKind::bool(true)),
        length("gutter", tl!("Gap between pages"), 0.0, 0.0, 200.0, 0.5).enabled_when("auto_gutter", false),
        length("bleed", tl!("Bleed"), 0.0, 0.0, 50.0, 0.5).enabled_when("auto_gutter", true),
        Param::new("crop", tl!("Crop marks"), ParamKind::choice(CROPS.iter().map(|&c| (c.to_string(), crop_name(c))).collect(), Some(d.crop.clone()))),
        Param::new("fold", tl!("Fold marks"), ParamKind::bool(true)).enabled_when("layout", "saddle_stitch"),
        length("creep", tl!("Creep for each sheet"), 0.0, 0.0, 10.0, 0.05).enabled_when("layout", "saddle_stitch"),
        Param::read_only_text(
            "note",
            "",
            tl!("The sheets open as a new document and the open one is not changed. Every page must be the same size, and comments and form fields are not drawn on the sheets."),
        )
        .full_width(),
    ]
}

impl PdfCraftApp {
    /// Opens Impose for press over the active document.
    pub(crate) fn open_impose(&mut self, ctx: &egui::Context) {
        if self.active_ids().is_none() {
            return;
        }
        let unit = self.units;
        let mut fields = DialogFields::new();
        self.impose_draft.write(&mut fields, unit.per_point());
        let dialog = HostedParamDialog::new(ctx, KEY, fields, move |fields| {
            ParamDialog::new(KEY, tl!("Impose for press"), params(unit)).values(Bind::bound(fields)).ok_label(Label::from(tl!("Impose")))
        });
        crate::dialogs::host::open(self, dialog);
    }

    /// Imposes when the dialog was answered with OK.
    pub(crate) fn impose_pass(&mut self) {
        let Some(answer) = self.dialogs.take_by_id::<HostedParamDialog>(dialog_id(KEY)) else { return };
        let Some(result) = answer.ok() else { return };
        self.impose_draft.read(&result.fields, self.units.per_point());
        self.run_impose();
    }

    /// The sheets as a new tab, or the reason they could not be made.
    fn run_impose(&mut self) {
        let Some((_, id)) = self.active_ids() else { return };
        let Some(name) = self.session.get(id).map(|d| d.name.clone()) else { return };
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        match self.session.impose_pdf(id, &self.impose_draft.template_json()) {
            Ok(bytes) => match self.open_new_document(&format!("{stem}-imposed.pdf"), Arc::new(bytes)) {
                Ok(()) => self.notify_tr("Imposed onto press sheets"),
                Err(e) => self.notify_error(e),
            },
            Err(e) => self.notify_error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(d: &ImposeDraft) -> serde_json::Value {
        serde_json::from_str(&d.template_json()).expect("the template is JSON")
    }

    #[test]
    fn the_sheet_size_is_given_in_millimetres() {
        let t = parse(&ImposeDraft::default());
        let size = t["sheet"]["size"].as_array().expect("size");
        assert!((size[0].as_f64().expect("w") - 450.0).abs() < 1e-6 && (size[1].as_f64().expect("h") - 320.0).abs() < 1e-6, "{t}");
    }

    #[test]
    fn creep_and_fold_marks_belong_to_booklets_only() {
        let booklet = ImposeDraft { creep: 2.0, fold: true, ..ImposeDraft::default() };
        let grid = ImposeDraft { layout: "sequential".into(), creep: 2.0, fold: true, ..ImposeDraft::default() };
        assert!(parse(&booklet)["creep"]["per_sheet"].as_f64().is_some_and(|c| c > 0.0));
        assert_eq!(parse(&booklet)["marks"]["fold"], true);
        assert_eq!(parse(&grid)["creep"]["per_sheet"].as_f64(), Some(0.0));
        assert_eq!(parse(&grid)["marks"]["fold"], false);
    }

    #[test]
    fn the_gap_is_automatic_or_a_length() {
        assert_eq!(parse(&ImposeDraft::default())["gutter"], "auto");
        let fixed = ImposeDraft { auto_gutter: false, gutter: 10.0 * PT_PER_MM, ..ImposeDraft::default() };
        assert!(parse(&fixed)["gutter"].as_f64().is_some_and(|g| (g - 10.0).abs() < 1e-6));
    }

    #[test]
    fn a_draft_survives_the_dialog_in_any_unit() {
        let d = ImposeDraft { layout: "cut_and_collate".into(), cols: 3, rows: 2, creep: 1.5, bleed: 6.0, ..ImposeDraft::default() };
        let mut fields = DialogFields::new();
        d.write(&mut fields, 1.0 / 72.0);
        let mut back = ImposeDraft::default();
        back.read(&fields, 1.0 / 72.0);
        assert_eq!(back, d);
    }
}
