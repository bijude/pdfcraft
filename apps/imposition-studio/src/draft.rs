//! The settings the window holds, in millimetres, and the press-sheet template they describe.

use serde_json::json;

pub const LAYOUTS: [&str; 4] = ["saddle_stitch", "sequential", "cut_and_collate", "step_repeat"];
pub const CROPS: [&str; 3] = ["none", "outside", "every_page"];

pub fn layout_name(id: &str) -> &'static str {
    match id {
        "saddle_stitch" => "Booklet (folded and stitched)",
        "sequential" => "Pages in order across the sheet",
        "cut_and_collate" => "Cut and stack",
        _ => "One page repeated",
    }
}

pub fn crop_name(id: &str) -> &'static str {
    match id {
        "none" => "No crop marks",
        "outside" => "Around the block of pages",
        _ => "Around every page",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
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

impl Default for Draft {
    fn default() -> Self {
        // A common 450 x 320 mm press sheet.
        Self {
            layout: "saddle_stitch".into(),
            sheet_w: 450.0,
            sheet_h: 320.0,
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

impl Draft {
    /// The prepress template (JSON, millimetres) these settings describe.
    pub fn template_json(&self) -> String {
        let booklet = self.layout == "saddle_stitch";
        json!({
            "version": 1,
            "sheet": { "size": [self.sheet_w, self.sheet_h], "margin": 10 },
            "layout": { "kind": self.layout, "cols": self.cols, "rows": self.rows },
            "gutter": if self.auto_gutter { json!("auto") } else { json!(self.gutter) },
            "marks": { "crop": self.crop, "offset": 3, "length": 5, "fold": booklet && self.fold },
            "bleed": { "size": self.bleed },
            "creep": { "per_sheet": if booklet { self.creep } else { 0.0 } },
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creep_and_fold_marks_belong_to_booklets_only() {
        let grid = Draft { layout: "sequential".into(), creep: 2.0, fold: true, ..Draft::default() };
        let t: serde_json::Value = serde_json::from_str(&grid.template_json()).unwrap_or_default();
        assert_eq!(t["creep"]["per_sheet"].as_f64(), Some(0.0));
        assert_eq!(t["marks"]["fold"], false);
    }
}
