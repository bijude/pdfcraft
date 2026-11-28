/// A cell holds a 1-based source page number, or `None` for a blank.
pub type Cell = Option<u32>;

/// One physical sheet: front and back, each a list of cells in left-to-right order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub front: Vec<Cell>,
    pub back: Vec<Cell>,
}

fn page(n: u32, total: u32) -> Cell {
    if n >= 1 && n <= total { Some(n) } else { None }
}

/// Saddle stitch, 2-up. Pads page count up to a multiple of 4.
/// Sheet i (0-based) of N padded pages: front = N-2i, 2i+1; back = 2i+2, N-2i-1.
pub fn saddle_stitch(pages: u32) -> Vec<Sheet> {
    let n = pages.div_ceil(4) * 4;
    (0..n / 4)
        .map(|i| Sheet {
            front: vec![page(n - 2 * i, pages), page(2 * i + 1, pages)],
            back: vec![page(2 * i + 2, pages), page(n - 2 * i - 1, pages)],
        })
        .collect()
}

/// Sequential: cell c on sheet s holds page s*k+c+1 (k = cells per sheet side).
pub fn sequential(pages: u32, k: u32) -> Vec<Vec<Cell>> {
    let sheets = pages.div_ceil(k);
    (0..sheets).map(|s| (0..k).map(|c| page(s * k + c + 1, pages)).collect()).collect()
}

/// Cut and collate: S = ceil(N/k); cell c on sheet s holds page c*S+s+1.
pub fn cut_and_collate(pages: u32, k: u32) -> Vec<Vec<Cell>> {
    let s_total = pages.div_ceil(k);
    (0..s_total).map(|s| (0..k).map(|c| page(c * s_total + s + 1, pages)).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saddle_32_sheet1() {
        let s = saddle_stitch(32);
        assert_eq!(s.len(), 8);
        assert_eq!(s[0].front, vec![Some(32), Some(1)]);
        assert_eq!(s[0].back, vec![Some(2), Some(31)]);
        assert_eq!(s[7].front, vec![Some(18), Some(15)]);
    }

    #[test]
    fn saddle_pads_with_blanks() {
        let s = saddle_stitch(6);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].front, vec![None, Some(1)]);
        assert_eq!(s[0].back, vec![Some(2), None]);
    }

    #[test]
    fn every_page_once() {
        for n in 1..=70 {
            let mut seen = vec![0; n as usize + 1];
            for sh in saddle_stitch(n) {
                for c in sh.front.iter().chain(&sh.back).flatten() {
                    seen[*c as usize] += 1;
                }
            }
            assert!(seen[1..].iter().all(|&x| x == 1), "n={n}");
        }
    }

    #[test]
    fn sequential_and_cut_collate() {
        assert_eq!(sequential(8, 4)[1], vec![Some(5), Some(6), Some(7), Some(8)]);
        let cc = cut_and_collate(8, 4); // S=2
        assert_eq!(cc[0], vec![Some(1), Some(3), Some(5), Some(7)]);
        assert_eq!(cc[1], vec![Some(2), Some(4), Some(6), Some(8)]);
    }
}
