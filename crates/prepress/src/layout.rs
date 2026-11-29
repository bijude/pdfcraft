use crate::order::{Sheet, saddle_stitch};

/// Sections: split the job into sections of `per_section` pages (multiple of 4),
/// saddle-stitch each section, then offset page numbers. Last section may be shorter.
pub fn sectioned_saddle_stitch(pages: u32, per_section: u32) -> Result<Vec<Sheet>, String> {
    if per_section < 4 || !per_section.is_multiple_of(4) {
        return Err(format!("section size {per_section} must be a multiple of 4, at least 4"));
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start < pages {
        let n = per_section.min(pages - start);
        for sh in saddle_stitch(n) {
            let shift = |c: Option<u32>| c.map(|p| p + start);
            out.push(Sheet { front: sh.front.into_iter().map(shift).collect(), back: sh.back.into_iter().map(shift).collect() });
        }
        start += n;
    }
    Ok(out)
}

/// For each sheet that `sectioned_saddle_stitch` makes: its place within its section and how many sheets the section has.
/// Creep is worked out inside a section, because each section is folded and gathered on its own.
pub fn section_positions(pages: u32, per_section: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < pages && per_section > 0 {
        let n = per_section.min(pages - start);
        let sheets = n.div_ceil(4);
        out.extend((0..sheets).map(|i| (i, sheets)));
        start += n;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    None,
    Quarter,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub cols: u32,
    pub rows: u32,
    pub rotation: Rotation,
}

impl Fit {
    pub fn count(&self) -> u32 {
        self.cols * self.rows
    }
}

fn grid(area: f64, cell: f64, gap: f64) -> u32 {
    if cell <= 0.0 || area + 0.01 < cell { 0 } else { ((area + gap + 0.01) / (cell + gap)).floor() as u32 }
}

/// Best fit for step and repeat: try unrotated and 90-degree rotated cells,
/// return whichever places more copies (unrotated wins ties).
pub fn best_fit(area: (f64, f64), cell: (f64, f64), gutter: (f64, f64)) -> Fit {
    let ((area_w, area_h), (cell_w, cell_h), (gx, gy)) = (area, cell, gutter);
    let a = Fit { cols: grid(area_w, cell_w, gx), rows: grid(area_h, cell_h, gy), rotation: Rotation::None };
    let b = Fit { cols: grid(area_w, cell_h, gx), rows: grid(area_h, cell_w, gy), rotation: Rotation::Quarter };
    if b.count() > a.count() { b } else { a }
}

/// Creep shift (same units as `creep`) for sheet `i` (0 = outermost) of `sheets`.
/// Positive creep: innermost sheet stays put, outer sheets move away from the spine
/// by growing amounts. Exact thickness definition is to be pinned by a printed fixture.
pub fn creep_shift(i: u32, sheets: u32, creep: f64) -> f64 {
    creep * f64::from(sheets - 1 - i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_8_sheet1() {
        let s = sectioned_saddle_stitch(32, 8).unwrap();
        assert_eq!(s.len(), 8); // 4 sections x 2 sheets
        // Pages 1 and 8 share sheet 1 front (order within the pair follows saddle stitch: 8 | 1).
        assert_eq!(s[0].front, vec![Some(8), Some(1)]);
        assert_eq!(s[2].front, vec![Some(16), Some(9)]);
    }

    #[test]
    fn creep_is_counted_inside_each_section() {
        // 20 pages in sections of 8: two full sections of two sheets, then a short one of one sheet.
        assert_eq!(section_positions(20, 8), vec![(0, 2), (1, 2), (0, 2), (1, 2), (0, 1)]);
        assert_eq!(section_positions(20, 8).len(), sectioned_saddle_stitch(20, 8).map_or(0, |s| s.len()));
    }

    #[test]
    fn rejects_bad_section_size() {
        assert!(sectioned_saddle_stitch(10, 6).is_err());
        assert!(sectioned_saddle_stitch(10, 0).is_err());
    }

    #[test]
    fn short_last_section() {
        let s = sectioned_saddle_stitch(10, 8).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s[2].front, vec![None, Some(9)]);
    }

    #[test]
    fn best_fit_rotates_when_better() {
        // 100x300 cells on a 300x100 area: only fits rotated.
        let f = best_fit((300.0, 100.0), (100.0, 300.0), (0.0, 0.0));
        assert_eq!(f.rotation, Rotation::Quarter);
        assert_eq!(f.count(), 1);
        // 6 across rotated beats 0 unrotated: 50x100 cells on 300x50 area -> rotated 100x50 gives 3.
        assert_eq!(best_fit((300.0, 50.0), (50.0, 100.0), (0.0, 0.0)).count(), 3);
        // Square-ish: unrotated wins ties.
        assert_eq!(best_fit((200.0, 200.0), (100.0, 100.0), (0.0, 0.0)).rotation, Rotation::None);
    }

    #[test]
    fn the_gap_down_can_differ_from_the_gap_across() {
        // 100 mm cells: 210 across holds two with a 10 mm gap; 210 down holds only one when the gap down is 20 mm.
        assert_eq!(best_fit((210.0, 210.0), (100.0, 100.0), (10.0, 10.0)).count(), 4);
        assert_eq!(best_fit((210.0, 210.0), (100.0, 100.0), (10.0, 20.0)).count(), 2);
    }

    #[test]
    fn gutter_counts() {
        assert_eq!(best_fit((210.0, 100.0), (100.0, 100.0), (10.0, 10.0)).count(), 2); // 100+10+100=210
        assert_eq!(best_fit((209.0, 100.0), (100.0, 100.0), (10.0, 10.0)).count(), 1);
    }

    #[test]
    fn creep_growth() {
        assert_eq!(creep_shift(7, 8, 0.1), 0.0);
        assert!((creep_shift(0, 8, 0.1) - 0.7).abs() < 1e-12);
    }
}
