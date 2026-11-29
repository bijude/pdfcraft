//! Text stuck onto the sheets: labels, page numbers, sheet numbers and running counters.

use crate::json::J;
use crate::placement::Rect;
use crate::template::MarkSides;

/// Points in a millimetre.
const PT: f64 = 72.0 / 25.4;

/// Whether an element sits once on each sheet side or once on each page placed on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Sheet,
    Page,
}

/// One piece of text. In `text`, `{page}` is the source page number (page scope), `{sheet}` and `{sheets}` the
/// sheet's number and the count of sheets, `{side}` is front or back, and `{counter}` is the running number
/// (`prefix`, then `start` stepping by `step` per page or per sheet, padded with zeros to `digits`).
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub text: String,
    pub scope: Scope,
    /// Where it sits in the sheet or page box: across 0 = left, 1 = right; down 0 = top, 1 = bottom.
    pub anchor: (f64, f64),
    /// Push from that anchor, in millimetres: right and up.
    pub nudge: (f64, f64),
    pub size: f64,
    pub rgb: (f64, f64, f64),
    pub sides: MarkSides,
    pub prefix: String,
    pub start: i64,
    pub step: i64,
    pub digits: usize,
}

impl Element {
    pub fn from_json(j: &J) -> Result<Element, String> {
        let pair = |key: &str, default: (f64, f64)| -> Result<(f64, f64), String> {
            match j.get(key).and_then(J::arr) {
                Some([a, b]) => Ok((a.num().ok_or(format!("element {key}"))?, b.num().ok_or(format!("element {key}"))?)),
                Some(_) => Err(format!("element {key} must be two numbers")),
                None => Ok(default),
            }
        };
        let (ah, av) = pair("anchor", (0.5, 1.0))?;
        let rgb = match j.get("color").and_then(J::arr) {
            Some([r, g, b]) => (
                r.num().ok_or("element color")?.clamp(0.0, 1.0),
                g.num().ok_or("element color")?.clamp(0.0, 1.0),
                b.num().ok_or("element color")?.clamp(0.0, 1.0),
            ),
            Some(_) => return Err("element color must be [red, green, blue]".into()),
            None => (0.0, 0.0, 0.0),
        };
        Ok(Element {
            text: j.get("text").and_then(J::str).ok_or("an element needs text")?.to_owned(),
            scope: match j.get("scope").and_then(J::str) {
                None | Some("sheet") => Scope::Sheet,
                Some("page") => Scope::Page,
                Some(o) => return Err(format!("unknown element scope {o}")),
            },
            anchor: (ah.clamp(0.0, 1.0), av.clamp(0.0, 1.0)),
            nudge: pair("nudge", (0.0, 0.0))?,
            size: j.get("size").and_then(J::num).filter(|s| *s >= 2.0 && *s <= 200.0).unwrap_or(8.0),
            rgb,
            sides: match j.get("sides").and_then(J::str) {
                None | Some("both") => MarkSides::Both,
                Some("front") => MarkSides::Front,
                Some("back") => MarkSides::Back,
                Some(o) => return Err(format!("unknown element sides {o}")),
            },
            prefix: j.get("prefix").and_then(J::str).unwrap_or("").to_owned(),
            start: j.get("start").and_then(J::num).map_or(1, |s| s as i64),
            step: j.get("step").and_then(J::num).map_or(1, |s| s as i64),
            digits: j.get("digits").and_then(J::num).map_or(0, |d| d.clamp(0.0, 12.0) as usize),
        })
    }
}

/// What an element's tokens stand for where it is drawn.
pub struct Where {
    pub sheet: u32,
    pub sheets: u32,
    pub back: bool,
    /// The source page number, for page scope.
    pub page: u32,
}

fn fill_in(e: &Element, w: &Where) -> String {
    let n = match e.scope {
        Scope::Page => i64::from(w.page.saturating_sub(1)),
        Scope::Sheet => i64::from(w.sheet),
    };
    let value = e.start.saturating_add(n.saturating_mul(e.step));
    let counter = format!("{}{value:0>width$}", e.prefix, width = e.digits);
    e.text
        .replace("{page}", &w.page.to_string())
        .replace("{sheets}", &w.sheets.to_string())
        .replace("{sheet}", &(w.sheet + 1).to_string())
        .replace("{side}", if w.back { "back" } else { "front" })
        .replace("{counter}", &counter)
}

/// Text safe inside a PDF string drawn in the built-in Helvetica: anything outside plain ASCII becomes `?`.
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// The content stream drawing `e` in `bx` (the sheet or a page's box, millimetres), using font `/Fx`.
pub fn draw(e: &Element, bx: Rect, w: &Where) -> String {
    let text = fill_in(e, w);
    if text.is_empty() {
        return String::new();
    }
    // Helvetica's average advance is a little over half an em; enough to centre and right-align by.
    let width_mm = text.chars().count() as f64 * 0.52 * e.size / PT;
    let height_mm = e.size / PT;
    let x = bx.x + (bx.w - width_mm) * e.anchor.0 + e.nudge.0;
    let y = bx.y + (bx.h - height_mm) * (1.0 - e.anchor.1) + e.nudge.1;
    let (r, g, b) = e.rgb;
    format!("q {r} {g} {b} rg BT /Fx {} Tf {} {} Td ({}) Tj ET Q\n", e.size, x * PT, y * PT, escape(&text))
}

/// Whether `e` belongs on this side.
pub fn on_side(e: &Element, back: bool) -> bool {
    match e.sides {
        MarkSides::Both => true,
        MarkSides::Front => !back,
        MarkSides::Back => back,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(json: &str) -> Element {
        Element::from_json(&crate::json::parse(json).expect("json")).expect("element")
    }

    fn here(sheet: u32, page: u32) -> Where {
        Where { sheet, sheets: 4, back: false, page }
    }

    #[test]
    fn a_running_number_counts_pages_in_page_scope_and_sheets_in_sheet_scope() {
        let bates = el(r#"{"text":"{counter}","scope":"page","prefix":"ABC-","start":100,"digits":6}"#);
        assert_eq!(fill_in(&bates, &here(0, 1)), "ABC-000100");
        assert_eq!(fill_in(&bates, &here(0, 3)), "ABC-000102");
        let sheet = el(r#"{"text":"Sheet {sheet} of {sheets} {side}"}"#);
        assert_eq!(fill_in(&sheet, &here(1, 0)), "Sheet 2 of 4 front");
    }

    #[test]
    fn text_that_could_break_the_page_stream_is_made_safe() {
        assert_eq!(escape("a(b)\\é"), "a\\(b\\)\\\\?");
    }

    #[test]
    fn right_and_bottom_anchors_sit_against_the_far_edges() {
        let e = el(r#"{"text":"x","anchor":[1,1]}"#);
        let bx = Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 };
        let s = draw(&e, bx, &here(0, 1));
        let nums: Vec<f64> = s.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        let (x, y) = (nums[nums.len() - 2] / PT, nums[nums.len() - 1] / PT);
        assert!(x > 90.0 && x < 100.0, "inside the right edge: {x}");
        assert!((0.0..5.0).contains(&y), "inside the bottom edge: {y}");
    }

    #[test]
    fn a_bad_element_is_refused() {
        let j = crate::json::parse(r#"{"scope":"page"}"#).expect("json");
        assert!(Element::from_json(&j).is_err());
    }
}
