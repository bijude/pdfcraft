//! The settings the window holds, in millimetres, and the press-sheet template they describe.

use serde::{Deserialize, Serialize};
use serde_json::json;

pub const LAYOUTS: [&str; 4] = ["saddle_stitch", "sequential", "cut_and_collate", "step_repeat"];
pub const CROPS: [&str; 3] = ["none", "outside", "every_page"];

/// Paper and press sheet sizes, wide side first (millimetres).
pub const PAPERS: [(&str, f64, f64); 11] = [
    ("A4 landscape", 297.0, 210.0),
    ("A3 landscape", 420.0, 297.0),
    ("A3+ landscape", 483.0, 329.0),
    ("SRA4 landscape", 320.0, 225.0),
    ("SRA3 landscape", 450.0, 320.0),
    ("Letter landscape", 279.4, 215.9),
    ("Tabloid landscape", 431.8, 279.4),
    ("12 x 18 in", 457.2, 304.8),
    ("13 x 19 in", 482.6, 330.2),
    ("500 x 700 mm (B2)", 700.0, 500.0),
    ("700 x 1000 mm (B1)", 1000.0, 700.0),
];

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

/// The name of the paper size these dimensions are, or "Custom".
pub fn paper_name(w: f64, h: f64) -> &'static str {
    PAPERS.iter().find(|(_, pw, ph)| (pw - w).abs() < 0.5 && (ph - h).abs() < 0.5).map_or("Custom", |p| p.0)
}

/// A piece of text stuck onto the sheets or the pages: a label, a page number, a running number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stuck {
    /// Words, with {page}, {sheet}, {sheets}, {side} and {counter} standing for their values.
    pub text: String,
    /// On every "page" placed, or once on every "sheet".
    pub scope: String,
    /// Where in the page or sheet, each 0, 1 or 2: left/middle/right and top/middle/bottom.
    pub at_h: u8,
    pub at_v: u8,
    pub size: f64,
    pub prefix: String,
    pub start: u32,
    pub digits: u32,
    /// "both", "front" or "back".
    pub sides: String,
}

impl Default for Stuck {
    fn default() -> Self {
        Self {
            text: String::new(),
            scope: "page".into(),
            at_h: 1,
            at_v: 2,
            size: 8.0,
            prefix: String::new(),
            start: 1,
            digits: 0,
            sides: "both".into(),
        }
    }
}

/// Ready-made pieces of stuck-on text to start from.
pub fn stuck_examples() -> Vec<(&'static str, Stuck)> {
    vec![
        ("Page number", Stuck { text: "{page}".into(), ..Stuck::default() }),
        ("Sheet label", Stuck { text: "Sheet {sheet} of {sheets} {side}".into(), scope: "sheet".into(), at_v: 0, ..Stuck::default() }),
        ("Running number", Stuck { text: "{counter}".into(), prefix: "ABC-".into(), digits: 6, at_h: 2, ..Stuck::default() }),
    ]
}

/// A change to one position of the layout: leave it empty, put another page there, or turn it half way round.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    /// "front" or "back".
    pub side: String,
    /// The sheet it applies to (1 = first), or every sheet.
    pub sheet: Option<u32>,
    /// The position, from 1.
    pub position: u32,
    /// "empty", "rotate180" or "page".
    pub action: String,
    pub page: u32,
}

impl Edit {
    pub fn describe(&self) -> String {
        let which = self.sheet.map_or("Every sheet".to_string(), |n| format!("Sheet {n}"));
        let what = match self.action.as_str() {
            "empty" => "left empty".to_string(),
            "rotate180" => "turned upside down".to_string(),
            _ => format!("shows page {}", self.page),
        };
        format!("{which}, {}, position {}: {what}", self.side, self.position)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub layout: String,
    pub sheet_w: f64,
    pub sheet_h: f64,
    pub margin: f64,
    pub cols: u32,
    pub rows: u32,
    pub auto_gutter: bool,
    pub gutter: f64,
    /// A different gap between rows than between columns.
    pub gap_down_apart: bool,
    pub gap_down: f64,
    pub crop: String,
    pub crop_offset: f64,
    pub crop_length: f64,
    pub fold: bool,
    /// Line weight in points, colour (red, green, blue, 0 to 1) and which sides carry the marks.
    pub mark_weight: f64,
    pub mark_color: [f32; 3],
    pub mark_sides: String,
    pub creep: f64,
    /// Pages in each section of a bound book; 0 = a single folded booklet.
    pub section_pages: u32,
    pub bleed: f64,
    /// Where the block of pages sits on the sheet, each 0, 1 or 2: left/middle/right and top/middle/bottom.
    pub align_h: u8,
    pub align_v: u8,
    /// Turn every page clockwise by 0, 90, 180 or 270 degrees.
    pub rotate: u32,
    /// When pages differ in size: "refuse", "centre" or "scale" (shrink to fit).
    pub mixed_sizes: String,
    /// Draw the pages' comments and form fields on the sheets.
    pub keep_annotations: bool,
    pub edits: Vec<Edit>,
    /// Text stuck onto pages or sheets.
    pub stuck: Vec<Stuck>,
}

impl Default for Draft {
    fn default() -> Self {
        // A common 450 x 320 mm press sheet.
        Self {
            layout: "saddle_stitch".into(),
            sheet_w: 450.0,
            sheet_h: 320.0,
            margin: 10.0,
            cols: 2,
            rows: 1,
            auto_gutter: true,
            gutter: 0.0,
            gap_down_apart: false,
            gap_down: 0.0,
            crop: "outside".into(),
            crop_offset: 3.0,
            crop_length: 5.0,
            fold: true,
            mark_weight: 0.25,
            mark_color: [0.0, 0.0, 0.0],
            mark_sides: "both".into(),
            creep: 0.0,
            section_pages: 0,
            bleed: 0.0,
            align_h: 1,
            align_v: 1,
            rotate: 0,
            mixed_sizes: "scale".into(),
            keep_annotations: true,
            edits: Vec::new(),
            stuck: Vec::new(),
        }
    }
}

/// The pages to impose, from the text in the range field (blank = all), counted from 0; the pages of a range
/// like `7,8,10-12` come in the order written, and `reverse` turns the whole list round.
pub fn pages_to_impose(text: &str, total: usize, reverse: bool) -> Result<Vec<usize>, String> {
    let mut pages = Vec::new();
    if text.trim().is_empty() {
        pages.extend(0..total);
    }
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let number = |t: &str| {
            t.trim().parse::<usize>().ok().filter(|n| (1..=total).contains(n)).ok_or(format!("\"{}\" is not a page between 1 and {total}", t.trim()))
        };
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (number(a)?, number(b)?);
                if a > b {
                    return Err(format!("\"{part}\" runs backwards"));
                }
                pages.extend(a - 1..b);
            }
            None => pages.push(number(part)? - 1),
        }
    }
    if reverse {
        pages.reverse();
    }
    Ok(pages)
}

impl Draft {
    /// How many positions one side of a sheet has, when that is fixed.
    fn positions(&self) -> u32 {
        match self.layout.as_str() {
            "saddle_stitch" => 2,
            "step_repeat" => u32::MAX,
            _ => self.cols * self.rows,
        }
    }

    /// The prepress template (JSON, millimetres) these settings describe.
    pub fn template_json(&self) -> String {
        let booklet = self.layout == "saddle_stitch";
        let rotate = [0, 90, 180, 270].into_iter().find(|r| *r == self.rotate).unwrap_or(0);
        json!({
            "version": 1,
            "sheet": { "size": [self.sheet_w, self.sheet_h], "margin": self.margin },
            "layout": { "kind": self.layout, "cols": self.cols, "rows": self.rows, "align": [f64::from(self.align_h.min(2)) / 2.0, f64::from(self.align_v.min(2)) / 2.0], "rotate": rotate, "mixed_sizes": self.mixed_sizes, "annotations": if self.keep_annotations { "keep" } else { "discard" }, "section_pages": if booklet && self.section_pages >= 4 { json!(self.section_pages / 4 * 4) } else { serde_json::Value::Null } },
            "gutter": if self.auto_gutter { json!("auto") } else { json!(self.gutter) },
            "elements": self.stuck.iter().filter(|s| !s.text.is_empty()).map(|s| json!({
                "text": s.text,
                "scope": s.scope,
                "anchor": [f64::from(s.at_h.min(2)) / 2.0, f64::from(s.at_v.min(2)) / 2.0],
                "size": s.size,
                "prefix": s.prefix,
                "start": s.start,
                "digits": s.digits,
                "sides": if booklet { s.sides.as_str() } else { "both" },
                "nudge": [0.0, if s.at_v == 2 { 4.0 } else if s.at_v == 0 { -4.0 } else { 0.0 }],
            })).collect::<Vec<_>>(),
            "gutter_down": if self.gap_down_apart && !self.auto_gutter { json!(self.gap_down) } else { serde_json::Value::Null },
            "marks": { "crop": self.crop, "offset": self.crop_offset, "length": self.crop_length, "fold": booklet && self.fold, "weight": self.mark_weight, "color": self.mark_color, "sides": if booklet { self.mark_sides.as_str() } else { "both" } },
            "bleed": { "size": self.bleed },
            "creep": { "per_sheet": if booklet { self.creep } else { 0.0 } },
            "overrides": self.edits.iter().filter(|e| e.position >= 1 && e.position <= self.positions()).map(|e| {
                let mut o = json!({ "side": e.side, "cell": e.position - 1, "page": match e.action.as_str() {
                    "empty" => json!("empty"),
                    "rotate180" => json!("rotate180"),
                    _ => json!(e.page.max(1)),
                } });
                if let Some(sheet) = e.sheet {
                    o["sheet"] = json!(sheet);
                }
                o
            }).collect::<Vec<_>>(),
        })
        .to_string()
    }
}

/// Ready-made starting points.
pub fn presets() -> Vec<(&'static str, Draft)> {
    let base = Draft::default();
    let grid = |cols, rows, layout: &str| Draft { layout: layout.into(), cols, rows, fold: false, ..Draft::default() };
    vec![
        ("Booklet on a 450 x 320 mm sheet", base.clone()),
        ("Booklet on A3 (A4 pages)", Draft { sheet_w: 420.0, sheet_h: 297.0, ..base.clone() }),
        ("2 up, pages in order", grid(2, 1, "sequential")),
        ("4 up, cut and stack", grid(2, 2, "cut_and_collate")),
        ("Business cards (repeat the page)", Draft { layout: "step_repeat".into(), crop: "every_page".into(), fold: false, bleed: 3.0, ..base }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(d: &Draft) -> serde_json::Value {
        serde_json::from_str(&d.template_json()).unwrap_or_default()
    }

    #[test]
    fn stuck_on_text_reaches_the_engine_and_empty_text_is_left_out() {
        let mut stuck = draft_examples();
        stuck.push(Stuck::default());
        let d = Draft { stuck, ..Draft::default() };
        let t = parse(&d);
        assert_eq!(t["elements"].as_array().map(Vec::len), Some(3));
        assert!(pdfcraft_prepress::template::Template::from_json(&d.template_json()).is_ok());
    }

    fn draft_examples() -> Vec<Stuck> {
        stuck_examples().into_iter().map(|(_, s)| s).collect()
    }

    #[test]
    fn a_separate_gap_down_is_sent_only_when_asked_for_and_set_by_hand() {
        let d = Draft { auto_gutter: false, gap_down_apart: true, gap_down: 7.0, ..Draft::default() };
        assert_eq!(parse(&d)["gutter_down"].as_f64(), Some(7.0));
        assert!(parse(&Draft { auto_gutter: true, ..d.clone() })["gutter_down"].is_null());
    }

    #[test]
    fn a_bound_book_asks_for_sections_and_a_booklet_alone_does_not() {
        let t = parse(&Draft { section_pages: 16, ..Draft::default() });
        assert_eq!(t["layout"]["section_pages"].as_u64(), Some(16));
        let t = parse(&Draft { layout: "sequential".into(), section_pages: 16, ..Draft::default() });
        assert!(t["layout"]["section_pages"].is_null());
    }

    #[test]
    fn creep_and_fold_marks_belong_to_booklets_only() {
        let t = parse(&Draft { layout: "sequential".into(), creep: 2.0, fold: true, ..Draft::default() });
        assert_eq!(t["creep"]["per_sheet"].as_f64(), Some(0.0));
        assert_eq!(t["marks"]["fold"], false);
    }

    #[test]
    fn a_saved_preset_comes_back_the_same_and_older_files_still_load() {
        let d = Draft { layout: "cut_and_collate".into(), cols: 3, bleed: 2.5, ..Draft::default() };
        let back: Result<Draft, _> = serde_json::from_str(&serde_json::to_string(&d).unwrap_or_default());
        assert_eq!(back.ok(), Some(d));
        let partial: Result<Draft, _> = serde_json::from_str(r#"{"layout":"sequential"}"#);
        assert_eq!(partial.map(|d| d.sheet_w).ok(), Some(Draft::default().sheet_w));
    }

    #[test]
    fn where_the_block_sits_reaches_the_template() {
        let d = Draft { layout: "sequential".into(), align_h: 0, align_v: 2, rotate: 180, ..Draft::default() };
        let t = pdfcraft_prepress::template::Template::from_json(&d.template_json()).map(|t| (t.align, t.rotate));
        assert_eq!(t, Ok(((0.0, 1.0), 180)));
    }

    #[test]
    fn page_ranges_follow_what_is_written() {
        assert_eq!(pages_to_impose("", 4, false), Ok(vec![0, 1, 2, 3]));
        assert_eq!(pages_to_impose("", 4, true), Ok(vec![3, 2, 1, 0]));
        assert_eq!(pages_to_impose("7,8, 10-12", 12, false), Ok(vec![6, 7, 9, 10, 11]));
        assert!(pages_to_impose("0", 4, false).is_err() && pages_to_impose("5", 4, false).is_err() && pages_to_impose("3-2", 4, false).is_err());
    }

    #[test]
    fn changes_to_positions_reach_the_template_and_stale_ones_are_dropped() {
        let edit = |position, action: &str| Edit { side: "front".into(), sheet: Some(1), position, action: action.into(), page: 7 };
        let d = Draft { edits: vec![edit(1, "empty"), edit(2, "page"), edit(3, "rotate180")], ..Draft::default() };
        // A booklet has two positions, so the third is dropped rather than refused.
        assert_eq!(parse(&d)["overrides"].as_array().map(Vec::len), Some(2));
        assert!(pdfcraft_prepress::template::Template::from_json(&d.template_json()).is_ok());
    }

    #[test]
    fn every_ready_made_preset_makes_a_template_the_engine_accepts() {
        for (name, d) in presets() {
            assert!(pdfcraft_prepress::template::Template::from_json(&d.template_json()).is_ok(), "{name}");
        }
    }
}
