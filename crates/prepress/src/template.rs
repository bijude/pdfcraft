//! Versioned JSON template -> typed settings.
use crate::geometry::{CropStyle, GutterInput, auto_gutter};
use crate::json::{J, parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SaddleStitch,
    Sequential,
    CutAndCollate,
    StepRepeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Empty,
    Page(u32),
    Rotate180,
}

/// Per-cell override: empty, a chosen source page or a half turn. `sheet` is 1-based; None = all sheets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Override {
    pub side: Side,
    pub sheet: Option<u32>,
    pub cell: u32,
    pub action: Action,
}

/// What to do when the source's pages are not all one size. Every page gets a cell as big as the largest page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mixed {
    /// Refuse, saying so.
    Refuse,
    /// Centre each page in its cell at its own size.
    Centre,
    /// Shrink each page to fit its cell (never enlarge), centred.
    Scale,
}

/// Which sides of a sheet carry the printer's marks. A one-sided job has only a front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkSides {
    Both,
    Front,
    Back,
}

#[derive(Debug, Clone)]
pub struct Template {
    pub overrides: Vec<Override>,
    pub kind: Kind,
    pub sheet_w: f64,
    pub sheet_h: f64,
    pub cols: u32,
    pub rows: u32,
    pub gutter: Option<f64>, // None = automatic
    /// Gap between rows when it differs from the gap between columns.
    pub gutter_down: Option<f64>,
    pub crop: CropStyle,
    pub crop_offset: f64,
    pub crop_length: f64,
    pub fold: bool,
    /// Text stuck onto the sheets.
    pub elements: Vec<crate::elements::Element>,
    /// Line weight (points) and colour (red, green, blue, each 0 to 1) of every mark, and which sides carry them.
    pub mark_weight: f64,
    pub mark_rgb: (f64, f64, f64),
    pub mark_sides: MarkSides,
    pub bleed: f64,
    pub creep: f64,
    pub margin: f64,
    /// Pages in each section of a bound book (a multiple of 4); None = one booklet.
    pub section: Option<u32>,
    /// Where the block of pages sits inside the margins: across then down, each 0 to 1 (0.5 = centred).
    pub align: (f64, f64),
    /// Turn every page half way round.
    pub turn_all: bool,
    /// Every page turned clockwise by this many degrees: 0, 90, 180 or 270.
    pub rotate: u32,
    pub mixed: Mixed,
    /// Draw the pages' comments and form fields on the sheets (true) or leave them out.
    pub keep_annotations: bool,
}

fn n(j: &J, path: &[&str]) -> Option<f64> {
    let mut c = j;
    for k in path {
        c = c.get(k)?;
    }
    c.num()
}

impl Template {
    pub fn from_json(text: &str) -> Result<Template, String> {
        let j = parse(text)?;
        if n(&j, &["version"]) != Some(1.0) {
            return Err("unsupported template version (need 1)".into());
        }
        let layout = j.get("layout").ok_or("missing layout")?;
        let kind = match layout.get("kind").and_then(J::str) {
            Some("saddle_stitch") => Kind::SaddleStitch,
            Some("sequential") => Kind::Sequential,
            Some("cut_and_collate") => Kind::CutAndCollate,
            Some("step_repeat") => Kind::StepRepeat,
            other => return Err(format!("unknown layout kind {other:?}")),
        };
        let size = j.get("sheet").and_then(|s| s.get("size")).and_then(J::arr).ok_or("missing sheet.size")?;
        if size.len() != 2 {
            return Err("sheet.size needs [w,h]".into());
        }
        let (cols, rows) = if kind == Kind::SaddleStitch {
            (2, 1)
        } else if kind == Kind::StepRepeat {
            (1, 1)
        } else {
            (
                layout.get("cols").and_then(J::num).ok_or("missing layout.cols")? as u32,
                layout.get("rows").and_then(J::num).ok_or("missing layout.rows")? as u32,
            )
        };
        if cols == 0 || rows == 0 {
            return Err("cols and rows must be at least 1".into());
        }
        let marks = j.get("marks");
        let crop = match marks.and_then(|m| m.get("crop")).and_then(J::str) {
            None | Some("none") => CropStyle::None,
            Some("outside") => CropStyle::Outside,
            Some("every_page") => CropStyle::Inside,
            Some(o) => return Err(format!("unknown crop mode {o}")),
        };
        let gutter = match j.get("gutter") {
            Some(J::Num(g)) => Some(*g),
            Some(J::Str(s)) if s == "auto" => None,
            None => None,
            _ => return Err("gutter must be a number or \"auto\"".into()),
        };
        let mut overrides = Vec::new();
        for o in j.get("overrides").and_then(J::arr).unwrap_or(&[]) {
            let side = match o.get("side").and_then(J::str) {
                Some("front") => Side::Front,
                Some("back") => Side::Back,
                None | Some("both") => Side::Both,
                Some(x) => return Err(format!("unknown override side {x}")),
            };
            let sheet = match o.get("sheet") {
                None => None,
                Some(J::Str(s)) if s == "all" => None,
                Some(J::Num(n)) if *n >= 1.0 => Some(*n as u32),
                _ => return Err("override sheet must be a number >= 1 or \"all\"".into()),
            };
            let cell = o.get("cell").and_then(J::num).ok_or("override needs a cell index")? as u32;
            if cell >= cols * rows && kind != Kind::StepRepeat {
                return Err(format!("override cell {cell} is outside the layout"));
            }
            let action = match o.get("page") {
                Some(J::Str(s)) if s == "empty" => Action::Empty,
                Some(J::Str(s)) if s == "rotate180" => Action::Rotate180,
                Some(J::Num(n)) if *n >= 1.0 => Action::Page(*n as u32),
                _ => return Err("override page must be \"empty\", \"rotate180\" or a page number".into()),
            };
            overrides.push(Override { side, sheet, cell, action });
        }
        Ok(Template {
            overrides,
            kind,
            sheet_w: size[0].num().ok_or("sheet.size")?,
            sheet_h: size[1].num().ok_or("sheet.size")?,
            cols,
            rows,
            gutter,
            gutter_down: match j.get("gutter_down") {
                None | Some(J::Null) => None,
                Some(v) => Some(v.num().filter(|g| *g >= 0.0).ok_or("gutter_down must be a number of at least 0")?),
            },
            crop,
            crop_offset: marks.and_then(|m| m.get("offset")).and_then(J::num).unwrap_or(3.0),
            crop_length: marks.and_then(|m| m.get("length")).and_then(J::num).unwrap_or(5.0),
            elements: match j.get("elements").and_then(J::arr) {
                Some(list) => list.iter().map(crate::elements::Element::from_json).collect::<Result<Vec<_>, _>>()?,
                None => Vec::new(),
            },
            fold: marks.and_then(|m| m.get("fold")).and_then(J::bool).unwrap_or(false),
            mark_weight: marks.and_then(|m| m.get("weight")).and_then(J::num).filter(|w| *w > 0.0 && *w <= 8.0).unwrap_or(0.25),
            mark_rgb: match marks.and_then(|m| m.get("color")).and_then(J::arr) {
                Some([r, g, b]) => (
                    r.num().ok_or("marks.color")?.clamp(0.0, 1.0),
                    g.num().ok_or("marks.color")?.clamp(0.0, 1.0),
                    b.num().ok_or("marks.color")?.clamp(0.0, 1.0),
                ),
                Some(_) => return Err("marks.color must be [red, green, blue]".into()),
                None => (0.0, 0.0, 0.0),
            },
            mark_sides: match marks.and_then(|m| m.get("sides")).and_then(J::str) {
                None | Some("both") => MarkSides::Both,
                Some("front") => MarkSides::Front,
                Some("back") => MarkSides::Back,
                Some(o) => return Err(format!("unknown marks.sides {o}")),
            },
            bleed: n(&j, &["bleed", "size"]).unwrap_or(0.0),
            creep: n(&j, &["creep", "per_sheet"]).unwrap_or(0.0),
            margin: n(&j, &["sheet", "margin"]).unwrap_or(10.0),
            section: match layout.get("section_pages").and_then(J::num) {
                Some(s) if kind == Kind::SaddleStitch && s >= 4.0 && s.fract() == 0.0 && (s as u32).is_multiple_of(4) => Some(s as u32),
                Some(_) => return Err("section_pages must be a multiple of 4, at least 4, and belongs to a booklet".into()),
                None => None,
            },
            align: match layout.get("align").and_then(J::arr) {
                Some([h, v]) => (h.num().ok_or("layout.align")?.clamp(0.0, 1.0), v.num().ok_or("layout.align")?.clamp(0.0, 1.0)),
                Some(_) => return Err("layout.align must be [across, down]".into()),
                None => (0.5, 0.5),
            },
            rotate: match layout.get("rotate").and_then(J::num) {
                None => 0,
                Some(r) if [0.0, 90.0, 180.0, 270.0].contains(&r) => r as u32,
                Some(_) => return Err("layout.rotate must be 0, 90, 180 or 270".into()),
            },
            turn_all: layout.get("turn_all").and_then(J::bool).unwrap_or(false),
            keep_annotations: match layout.get("annotations").and_then(J::str) {
                None | Some("discard") => false,
                Some("keep") => true,
                Some(o) => return Err(format!("unknown annotations mode {o}")),
            },
            mixed: match layout.get("mixed_sizes").and_then(J::str) {
                None | Some("refuse") => Mixed::Refuse,
                Some("centre") => Mixed::Centre,
                Some("scale") => Mixed::Scale,
                Some(o) => return Err(format!("unknown mixed_sizes {o}")),
            },
        })
    }

    /// The gap across and the gap down, in millimetres.
    pub fn gaps(&self) -> (f64, f64) {
        let across = self.effective_gutter();
        (across, self.gutter_down.unwrap_or(across))
    }

    pub fn effective_gutter(&self) -> f64 {
        self.gutter.unwrap_or_else(|| {
            auto_gutter(GutterInput {
                crop: self.crop,
                crop_offset: self.crop_offset,
                crop_length: self.crop_length,
                bleed: self.bleed,
                bleed_outside_only: false,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loads_and_autos() {
        let t = Template::from_json(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"sequential","cols":2,"rows":3},"marks":{"crop":"every_page","offset":3,"length":5},"bleed":{"size":3}}"#).unwrap();
        assert_eq!((t.cols, t.rows), (2, 3));
        assert_eq!(t.effective_gutter(), 16.0);
    }
    #[test]
    fn parses_overrides() {
        let t = Template::from_json(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"},"overrides":[{"side":"front","sheet":1,"cell":0,"page":"empty"},{"cell":1,"page":"rotate180"},{"side":"back","cell":0,"page":7}]}"#).unwrap();
        assert_eq!(t.overrides.len(), 3);
        assert_eq!(t.overrides[0], Override { side: Side::Front, sheet: Some(1), cell: 0, action: Action::Empty });
        assert_eq!(t.overrides[1].side, Side::Both);
        assert_eq!(t.overrides[2].action, Action::Page(7));
        assert!(
            Template::from_json(r#"{"version":1,"sheet":{"size":[1,1]},"layout":{"kind":"saddle_stitch"},"overrides":[{"cell":5,"page":"empty"}]}"#)
                .is_err()
        );
    }

    #[test]
    fn rejects_bad() {
        assert!(Template::from_json(r#"{"version":2}"#).is_err());
        assert!(Template::from_json(r#"{"version":1,"sheet":{"size":[1,1]},"layout":{"kind":"nope"}}"#).is_err());
    }
}
