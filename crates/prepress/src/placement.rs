/// Rectangle in millimetres, origin bottom-left (PDF convention).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// Centre a cols x rows grid of trim-size cells on the sheet. Row 0 is the top row.
pub fn place_grid(sheet_w: f64, sheet_h: f64, cell_w: f64, cell_h: f64, cols: u32, rows: u32, gutter: f64) -> Vec<Rect> {
    let tw = f64::from(cols) * cell_w + f64::from(cols - 1) * gutter;
    let th = f64::from(rows) * cell_h + f64::from(rows - 1) * gutter;
    let x0 = (sheet_w - tw) / 2.0;
    let y0 = (sheet_h - th) / 2.0;
    let mut out = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            out.push(Rect { x: x0 + f64::from(c) * (cell_w + gutter), y: y0 + th - cell_h - f64::from(r) * (cell_h + gutter), w: cell_w, h: cell_h });
        }
    }
    out
}

/// Crop marks at the four trim corners of a cell: each corner gets one horizontal and one
/// vertical tick, starting `offset` away from the trim edge and `length` long.
pub fn crop_marks(r: Rect, offset: f64, length: f64) -> Vec<Line> {
    let (l, rt, b, t) = (r.x, r.x + r.w, r.y, r.y + r.h);
    let mut v = Vec::new();
    for (cx, dx) in [(l, -1.0), (rt, 1.0)] {
        for (cy, dy) in [(b, -1.0), (t, 1.0)] {
            v.push(Line { x1: cx + dx * offset, y1: cy, x2: cx + dx * (offset + length), y2: cy });
            v.push(Line { x1: cx, y1: cy + dy * offset, x2: cx, y2: cy + dy * (offset + length) });
        }
    }
    v
}

/// Fold marks at the sheet's vertical centre line, top and bottom ticks.
pub fn fold_marks(sheet_w: f64, sheet_h: f64, offset: f64, length: f64) -> Vec<Line> {
    let x = sheet_w / 2.0;
    vec![Line { x1: x, y1: sheet_h - offset, x2: x, y2: sheet_h - offset - length }, Line { x1: x, y1: offset, x2: x, y2: offset + length }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_up_centred() {
        let g = place_grid(450.0, 320.0, 210.0, 297.0, 2, 1, 0.0);
        assert_eq!(g[0], Rect { x: 15.0, y: 11.5, w: 210.0, h: 297.0 });
        assert_eq!(g[1].x, 225.0);
    }

    #[test]
    fn marks_stay_on_sheet() {
        let g = place_grid(450.0, 320.0, 210.0, 297.0, 2, 1, 0.0);
        for r in g {
            for m in crop_marks(r, 3.0, 5.0) {
                for (x, y) in [(m.x1, m.y1), (m.x2, m.y2)] {
                    assert!((0.0..=450.0).contains(&x) && (0.0..=320.0).contains(&y), "{m:?}");
                }
            }
        }
        assert_eq!(crop_marks(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, 1.0, 1.0).len(), 8);
    }

    #[test]
    fn no_overlap_with_gutter() {
        let g = place_grid(300.0, 200.0, 90.0, 90.0, 3, 2, 10.0);
        assert_eq!(g.len(), 6);
        assert!(g[1].x >= g[0].x + g[0].w + 10.0 - 1e-9);
    }
}
