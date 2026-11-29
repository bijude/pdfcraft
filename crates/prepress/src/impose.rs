//! Writes the imposed sheets as a new PDF from an open [`Document`]: each source page becomes a
//! Form XObject, and every sheet side places forms by matrix, with crop and fold marks drawn on top.

use std::collections::BTreeSet;

use pdfcraft_content::Matrix;
use pdfcraft_cos::{DecodeBudget, Dict, Document, ObjRef, Object, SaveOptions, Stream, write_full};

use crate::elements::{self, Scope};
use crate::geometry::CropStyle;
use crate::layout::{Rotation, best_fit, creep_shift, section_positions, sectioned_saddle_stitch};
use crate::order::{Cell, cut_and_collate, saddle_stitch, sequential};
use crate::placement::{Line, Rect, crop_marks, fold_marks, place_grid};
use crate::template::{Action, Kind, MarkSides, Mixed, Side, Template};

const PT: f64 = 72.0 / 25.4;

#[derive(Debug, thiserror::Error)]
pub enum PrepressError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Cos(#[from] pdfcraft_cos::CosError),
}

fn invalid<T>(msg: impl Into<String>) -> Result<T, PrepressError> {
    Err(PrepressError::Invalid(msg.into()))
}

/// One side of one sheet: its 0-based sheet number, the page in each cell, and which cells turn 180°.
struct SideSpec {
    sheet: u32,
    /// Where the sheet falls among those folded together (its place, and how many), for creep.
    creep_at: (u32, u32),
    cells: Vec<Cell>,
    flip: Vec<bool>,
    /// The back of a sheet (only a booklet has one).
    back: bool,
}

fn n(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn base_sides(kind: Kind, pages: u32, cells: u32, section: Option<u32>) -> Result<Vec<SideSpec>, PrepressError> {
    let plain = |sheet: u32, cells: Vec<Cell>| SideSpec { sheet, creep_at: (0, 1), flip: vec![false; cells.len()], cells, back: false };
    Ok(match kind {
        Kind::SaddleStitch => {
            let (sheets, at) = match section {
                Some(per) => (sectioned_saddle_stitch(pages, per).map_err(PrepressError::Invalid)?, section_positions(pages, per)),
                None => {
                    let sheets = saddle_stitch(pages);
                    let m = u32::try_from(sheets.len()).unwrap_or(0);
                    let at = (0..m).map(|i| (i, m)).collect();
                    (sheets, at)
                }
            };
            let side =
                |sheet: u32, creep_at: (u32, u32), cells: Vec<Cell>| SideSpec { sheet, creep_at, flip: vec![false; cells.len()], cells, back: false };
            sheets.into_iter().zip(at).zip(0u32..).flat_map(|((s, at), i)| [side(i, at, s.front), side(i, at, s.back)]).collect()
        }
        Kind::Sequential => sequential(pages, cells).into_iter().zip(0u32..).map(|(c, i)| plain(i, c)).collect(),
        Kind::CutAndCollate => cut_and_collate(pages, cells).into_iter().zip(0u32..).map(|(c, i)| plain(i, c)).collect(),
        Kind::StepRepeat => (0..pages).map(|i| plain(i, vec![Some(i + 1); cells as usize])).collect(),
    })
}

fn apply_overrides(sides: &mut [SideSpec], t: &Template, pages: u32) -> Result<(), PrepressError> {
    let saddle = t.kind == Kind::SaddleStitch;
    for o in &t.overrides {
        for (idx, side) in sides.iter_mut().enumerate() {
            let back = saddle && idx % 2 == 1;
            let side_ok = match o.side {
                Side::Both => true,
                Side::Front => !back,
                Side::Back => back,
            };
            let cell = o.cell as usize;
            if !side_ok || o.sheet.is_some_and(|s| s != side.sheet + 1) || cell >= side.cells.len() {
                continue;
            }
            match o.action {
                Action::Empty => side.cells[cell] = None,
                Action::Page(p) if p == 0 || p > pages => {
                    return invalid(format!("override page {p} is outside the {pages}-page source"));
                }
                Action::Page(p) => side.cells[cell] = Some(p),
                Action::Rotate180 => side.flip[cell] = true,
            }
        }
    }
    Ok(())
}

/// The appearance of each visible comment and form field on `page`: the content that draws them on the page's
/// own coordinates, and the names and objects of the appearances it uses.
fn annotation_forms(doc: &Document, page: &pdfcraft_model::Page) -> (String, Vec<(Vec<u8>, ObjRef)>) {
    let mut drawn = String::new();
    let mut forms = Vec::new();
    let list = page.dict.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default();
    for a in list {
        let Some(annot) = doc.resolve(&a).as_dict().cloned() else { continue };
        let flags = annot.int(b"F").unwrap_or(0);
        // Hidden (bit 2) or not to be shown on screen (bit 6); pop-up windows have no appearance of their own.
        if flags & 2 != 0 || flags & 32 != 0 || annot.name(b"Subtype") == Some(b"Popup") {
            continue;
        }
        let Some(normal) = annot.get(b"AP").map(|v| doc.resolve(v)).and_then(|v| v.as_dict().and_then(|ap| ap.get(b"N").cloned())) else { continue };
        let form_ref = match &*doc.resolve(&normal) {
            Object::Dict(states) => {
                let state = annot.name(b"AS").unwrap_or_default();
                states.get(state).and_then(Object::as_ref)
            }
            _ => normal.as_ref(),
        };
        let Some(form_ref) = form_ref else { continue };
        let Object::Stream(s) = &*doc.get(form_ref) else { continue };
        let numbers = |v: Option<&Object>| -> Option<Vec<f64>> {
            let v = v.map(|v| doc.resolve(v))?;
            v.as_array()?.iter().map(|o| doc.resolve(o).as_f64()).collect()
        };
        let (Some(rect), Some(bbox)) = (numbers(annot.get(b"Rect")), numbers(s.dict.get(b"BBox"))) else { continue };
        let matrix = numbers(s.dict.get(b"Matrix")).filter(|m| m.len() == 6).unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        if rect.len() != 4 || bbox.len() != 4 {
            continue;
        }
        // The appearance's box after its own matrix, then stretched onto the annotation's rectangle.
        let corners = [(bbox[0], bbox[1]), (bbox[2], bbox[1]), (bbox[0], bbox[3]), (bbox[2], bbox[3])];
        let moved: Vec<(f64, f64)> =
            corners.iter().map(|(x, y)| (matrix[0] * x + matrix[2] * y + matrix[4], matrix[1] * x + matrix[3] * y + matrix[5])).collect();
        let lo = |f: fn(&(f64, f64)) -> f64| moved.iter().map(f).fold(f64::INFINITY, f64::min);
        let hi = |f: fn(&(f64, f64)) -> f64| moved.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
        let (bx0, by0, bx1, by1) = (lo(|p| p.0), lo(|p| p.1), hi(|p| p.0), hi(|p| p.1));
        let (rx0, ry0) = (rect[0].min(rect[2]), rect[1].min(rect[3]));
        let (rw, rh) = ((rect[0] - rect[2]).abs(), (rect[1] - rect[3]).abs());
        if bx1 - bx0 <= 0.0 || by1 - by0 <= 0.0 {
            continue;
        }
        let (sx, sy) = (rw / (bx1 - bx0), rh / (by1 - by0));
        let name = format!("An{}", forms.len());
        drawn.push_str(&format!("q {} 0 0 {} {} {} cm /{name} Do Q\n", n(sx), n(sy), n(rx0 - bx0 * sx), n(ry0 - by0 * sy)));
        forms.push((name.into_bytes(), form_ref));
    }
    (drawn, forms)
}

/// The form for one source page: its content wrapped in q/Q, BBox = crop box, own Resources shared by reference.
fn page_form(doc: &mut Document, page: &pdfcraft_model::Page, number: usize, keep_annotations: bool) -> Result<ObjRef, PrepressError> {
    let mut body = Vec::new();
    if let Some(contents) = page.dict.get(b"Contents") {
        let mut budget = DecodeBudget::page();
        for data in budget.decode_contents(doc, contents) {
            match data {
                Ok(d) => {
                    body.extend_from_slice(&d);
                    body.push(b' ');
                }
                Err(_) if budget.remaining() == 0 => return invalid(format!("page {number} has more content than can be imposed")),
                Err(_) => {}
            }
        }
    }
    let mut wrapped = b"q\n".to_vec();
    wrapped.extend_from_slice(&body);
    wrapped.extend_from_slice(b"\nQ\n");
    let mut resources = page.dict.get(b"Resources").cloned().unwrap_or_else(|| Object::Dict(Dict::new()));
    if keep_annotations {
        let (drawn, forms) = annotation_forms(doc, page);
        if !forms.is_empty() {
            let mut res = doc.resolve(&resources).as_dict().cloned().unwrap_or_default();
            let mut xo = res.get(b"XObject").map(|x| doc.resolve(x)).and_then(|x| x.as_dict().cloned()).unwrap_or_default();
            for (name, r) in forms {
                xo.set(name, Object::Ref(r));
            }
            res.set(b"XObject".to_vec(), Object::Dict(xo));
            resources = Object::Dict(res);
            wrapped.extend_from_slice(drawn.as_bytes());
        }
    }
    let crop = page.crop(doc);
    let mut d = Dict::new();
    d.set(b"Type".to_vec(), Object::name("XObject"));
    d.set(b"Subtype".to_vec(), Object::name("Form"));
    d.set(b"BBox".to_vec(), Object::Array(crop.iter().map(|v| Object::Real(*v)).collect()));
    d.set(b"Resources".to_vec(), resources);
    if let Some(g) = page.dict.get(b"Group") {
        d.set(b"Group".to_vec(), g.clone());
    }
    Ok(doc.add(Object::Stream(Stream::flate(d, &wrapped))))
}

/// Sheet-space matrix placing a display-space page (origin at its corner, size `dw` x `dh` points)
/// into cell `r`. `rotated` turns the page a quarter turn, `flip` a half turn.
fn cell_matrix(r: Rect, rotated: bool, flip: bool) -> [f64; 6] {
    let (x, y, w, h) = (r.x * PT, r.y * PT, r.w * PT, r.h * PT);
    match (rotated, flip) {
        (false, false) => [1.0, 0.0, 0.0, 1.0, x, y],
        (false, true) => [-1.0, 0.0, 0.0, -1.0, x + w, y + h],
        (true, false) => [0.0, 1.0, -1.0, 0.0, x + w, y],
        (true, true) => [0.0, -1.0, 1.0, 0.0, x, y + h],
    }
}

fn mark_lines(t: &Template, sheet: (f64, f64), cells: &[Rect]) -> Vec<Line> {
    let mut marks = Vec::new();
    if t.fold {
        marks.extend(fold_marks(sheet.0, sheet.1, 5.0, 5.0));
    }
    if t.crop != CropStyle::None {
        for r in cells {
            marks.extend(crop_marks(*r, t.crop_offset, t.crop_length));
        }
    }
    marks
}

/// Everything the sheet-writing loop needs that does not change between sides.
struct Job<'a> {
    t: &'a Template,
    cols: u32,
    rows: u32,
    cell_mm: (f64, f64),
    /// Whether pages sit on their side, and whether they are also turned half way round (together: clockwise quarter).
    rotated: bool,
    spin: bool,
    gutter: (f64, f64),
    /// How many sheets the job has.
    sheets: u32,
    forms: &'a [ObjRef],
    to_display: &'a [Matrix],
    /// Each page's displayed size in points.
    sizes: &'a [(f64, f64)],
    /// The size every cell has before rotation, in points.
    frame: (f64, f64),
}

/// The content stream and the page indices it draws, for one side.
fn side_content(job: &Job<'_>, side: &SideSpec, side_flip: &[bool]) -> (String, BTreeSet<usize>) {
    let t = job.t;
    // A booklet keeps its pages either side of the fold, so it is always centred.
    let align = if t.kind == Kind::SaddleStitch { (0.5, 0.5) } else { t.align };
    let mut cells = place_grid((t.sheet_w, t.sheet_h), job.cell_mm, (job.cols, job.rows), job.gutter, t.margin, align);
    if t.kind == Kind::SaddleStitch {
        let shift = creep_shift(side.creep_at.0, side.creep_at.1, t.creep);
        if let [left, right] = cells.as_mut_slice() {
            left.x -= shift;
            right.x += shift;
        }
    }
    let mut c = String::new();
    let mut used = BTreeSet::new();
    for ((r, cell), flip) in cells.iter().zip(&side.cells).zip(side_flip) {
        let Some(pg) = cell else { continue };
        let idx = (*pg as usize).saturating_sub(1);
        let Some(inv) = job.to_display.get(idx) else { continue };
        used.insert(idx);
        let [a, b, cc, d, e, f] = cell_matrix(*r, job.rotated, (*flip != t.turn_all) != job.spin);
        let [ua, ub, uc, ud, ue, uf] = inv.0;
        // A page smaller than its cell sits in the middle of it, shrunk to fit when asked.
        let (pw, ph) = job.sizes.get(idx).copied().unwrap_or(job.frame);
        let s = if t.mixed == Mixed::Scale { (job.frame.0 / pw).min(job.frame.1 / ph).min(1.0) } else { 1.0 };
        let (lx, ly) = ((job.frame.0 - s * pw) / 2.0, (job.frame.1 - s * ph) / 2.0);
        c.push_str(&format!(
            "q {} {} {} {} {} {} cm {} 0 0 {} {} {} cm {} {} {} {} {} {} cm /P{idx} Do Q\n",
            n(a),
            n(b),
            n(cc),
            n(d),
            n(e),
            n(f),
            n(s),
            n(s),
            n(lx),
            n(ly),
            n(ua),
            n(ub),
            n(uc),
            n(ud),
            n(ue),
            n(uf)
        ));
    }
    let wanted = match t.mark_sides {
        MarkSides::Both => true,
        MarkSides::Front => !side.back,
        MarkSides::Back => side.back,
    };
    if wanted {
        let (r, g, b) = t.mark_rgb;
        c.push_str(&format!("{} w {} {} {} RG\n", n(t.mark_weight), n(r), n(g), n(b)));
        for l in mark_lines(t, (t.sheet_w, t.sheet_h), &cells) {
            c.push_str(&format!("{} {} m {} {} l S\n", n(l.x1 * PT), n(l.y1 * PT), n(l.x2 * PT), n(l.y2 * PT)));
        }
    }
    for e in t.elements.iter().filter(|e| elements::on_side(e, side.back)) {
        let at = |page: u32| elements::Where { sheet: side.sheet, sheets: job.sheets, back: side.back, page };
        match e.scope {
            Scope::Sheet => c.push_str(&elements::draw(e, Rect { x: 0.0, y: 0.0, w: t.sheet_w, h: t.sheet_h }, &at(0))),
            Scope::Page => {
                for (r, cell) in cells.iter().zip(&side.cells) {
                    if let Some(pg) = cell {
                        c.push_str(&elements::draw(e, *r, &at(*pg)));
                    }
                }
            }
        }
    }
    (c, used)
}

fn check_uniform(sizes: &[(f64, f64)]) -> Result<(f64, f64), PrepressError> {
    let Some(&(w, h)) = sizes.first() else { return invalid("the source has no pages") };
    if sizes.iter().any(|&(pw, ph)| (pw - w).abs() > 0.5 * PT || (ph - h).abs() > 0.5 * PT) {
        return invalid("the pages are not all one size; choose how to handle mixed sizes (centre or shrink to fit)");
    }
    Ok((w, h))
}

/// The largest page of a source, in millimetres, as imposed (rotation applied): the size every cell has.
pub fn largest_page_mm(bytes: std::sync::Arc<Vec<u8>>) -> Option<(f64, f64)> {
    let src = Document::open(bytes).ok()?;
    let sizes: Vec<(f64, f64)> = pdfcraft_model::pages(&src).iter().map(|p| p.display_size(&src)).collect();
    if sizes.is_empty() {
        return None;
    }
    Some((sizes.iter().map(|s| s.0).fold(0.0, f64::max) / PT, sizes.iter().map(|s| s.1).fold(0.0, f64::max) / PT))
}

/// Where each page position sits on a sheet (millimetres, origin bottom-left, top row first), for pages of
/// `page_mm`. Empty for one page repeated, whose count depends on the fit. Creep is not applied.
pub fn cell_rects(t: &Template, page_mm: (f64, f64)) -> Vec<Rect> {
    let (cols, rows, align) = match t.kind {
        Kind::SaddleStitch => (2, 1, (0.5, 0.5)),
        Kind::Sequential | Kind::CutAndCollate => (t.cols, t.rows, t.align),
        Kind::StepRepeat => return Vec::new(),
    };
    if cols == 0 || rows == 0 {
        return Vec::new();
    }
    place_grid((t.sheet_w, t.sheet_h), page_mm, (cols, rows), t.gaps(), t.margin, align)
}

/// Impose `src` with template `t`. The result is a new, unencrypted PDF.
pub fn impose(src: &Document, t: &Template) -> Result<Vec<u8>, PrepressError> {
    let pages = pdfcraft_model::pages(src);
    let sizes: Vec<(f64, f64)> = pages.iter().map(|p| p.display_size(src)).collect();
    let (pw_pt, ph_pt) = if t.mixed == Mixed::Refuse {
        check_uniform(&sizes)?
    } else {
        let widest = sizes.iter().map(|s| s.0).fold(0.0, f64::max);
        let tallest = sizes.iter().map(|s| s.1).fold(0.0, f64::max);
        if sizes.is_empty() {
            return invalid("the source has no pages");
        }
        (widest, tallest)
    };
    let (pw, ph) = (pw_pt / PT, ph_pt / PT);
    let count = u32::try_from(pages.len()).map_err(|_| PrepressError::Invalid("too many pages".into()))?;
    let gutter = t.gaps();
    let turn = t.rotate;
    // Pages that are turned on their side take up a cell the other way round.
    let (fit_w, fit_h) = if turn % 180 == 90 { (ph, pw) } else { (pw, ph) };
    let (mut cols, mut rows, mut fit_turned) = (t.cols, t.rows, false);
    if t.kind == Kind::StepRepeat {
        let fit = best_fit((t.sheet_w - 2.0 * t.margin, t.sheet_h - 2.0 * t.margin), (fit_w, fit_h), gutter);
        if fit.count() == 0 {
            return invalid("the page does not fit on the sheet inside the margins");
        }
        (cols, rows, fit_turned) = (fit.cols, fit.rows, fit.rotation == Rotation::Quarter);
    }
    let mut sides = base_sides(t.kind, count, cols * rows, t.section)?;
    if t.kind == Kind::SaddleStitch {
        for (i, s) in sides.iter_mut().enumerate() {
            s.back = i % 2 == 1;
        }
    }
    apply_overrides(&mut sides, t, count)?;

    let mut doc = src.clone();
    let mut forms = Vec::with_capacity(pages.len());
    for (i, p) in pages.iter().enumerate() {
        forms.push(page_form(&mut doc, p, i + 1, t.keep_annotations)?);
    }
    let to_display: Vec<Matrix> = pages.iter().map(|p| Matrix(p.view_matrix(src)).invert().unwrap_or_default()).collect();
    // Clockwise degrees in all: the chosen turn, plus a quarter counter-clockwise if the fit laid pages on their side.
    let total = (turn + if fit_turned { 270 } else { 0 }) % 360;
    let (rotated, spin) = (total % 180 == 90, total == 90 || total == 180);
    let cell_mm = if rotated { (ph, pw) } else { (pw, ph) };
    let (block_w, block_h) = (
        f64::from(cols) * cell_mm.0 + f64::from(cols.saturating_sub(1)) * gutter.0,
        f64::from(rows) * cell_mm.1 + f64::from(rows.saturating_sub(1)) * gutter.1,
    );
    if block_w > t.sheet_w - 2.0 * t.margin + 0.01 || block_h > t.sheet_h - 2.0 * t.margin + 0.01 {
        return invalid(format!(
            "the pages do not fit on the sheet: they need {block_w:.0} x {block_h:.0} mm inside the margins, and the sheet has {:.0} x {:.0} mm",
            t.sheet_w - 2.0 * t.margin,
            t.sheet_h - 2.0 * t.margin
        ));
    }
    let sheets = sides.iter().map(|s| s.sheet + 1).max().unwrap_or(0);
    let font = if t.elements.is_empty() {
        None
    } else {
        let mut f = Dict::new();
        f.set(b"Type".to_vec(), Object::name("Font"));
        f.set(b"Subtype".to_vec(), Object::name("Type1"));
        f.set(b"BaseFont".to_vec(), Object::name("Helvetica"));
        f.set(b"Encoding".to_vec(), Object::name("WinAnsiEncoding"));
        Some(doc.add(Object::Dict(f)))
    };
    let job =
        Job { t, cols, rows, cell_mm, rotated, spin, gutter, sheets, forms: &forms, to_display: &to_display, sizes: &sizes, frame: (pw_pt, ph_pt) };

    let pages_root = doc.add(Object::Null);
    let mut kids = Vec::new();
    for side in &sides {
        let (content, used) = side_content(&job, side, &side.flip);
        let mut xo = Dict::new();
        for idx in used {
            if let Some(form) = job.forms.get(idx) {
                xo.set(format!("P{idx}").into_bytes(), Object::Ref(*form));
            }
        }
        let contents = doc.add(Object::Stream(Stream::flate(Dict::new(), content.as_bytes())));
        let mut res = Dict::new();
        res.set(b"XObject".to_vec(), Object::Dict(xo));
        if let Some(f) = font {
            let mut fonts = Dict::new();
            fonts.set(b"Fx".to_vec(), Object::Ref(f));
            res.set(b"Font".to_vec(), Object::Dict(fonts));
        }
        let mut p = Dict::new();
        p.set(b"Type".to_vec(), Object::name("Page"));
        p.set(b"Parent".to_vec(), Object::Ref(pages_root));
        let media = [0.0, 0.0, t.sheet_w * PT, t.sheet_h * PT];
        p.set(b"MediaBox".to_vec(), Object::Array(media.iter().map(|v| Object::Real(*v)).collect()));
        p.set(b"Resources".to_vec(), Object::Dict(res));
        p.set(b"Contents".to_vec(), Object::Ref(contents));
        kids.push(Object::Ref(doc.add(Object::Dict(p))));
    }
    finish(src, doc, pages_root, kids)
}

/// The source's catalog dictionary.
fn src_root(src: &Document) -> Option<Dict> {
    src.trailer().get(b"Root").and_then(|r| src.resolve(r).as_dict().cloned())
}

/// What a source says about print standards: the PDF/X version it declares and its output condition.
/// This reads what the file claims; it does not check that the file follows the standard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdfxStatus {
    pub version: Option<String>,
    pub output_condition: Option<String>,
}

pub fn pdfx_status(bytes: std::sync::Arc<Vec<u8>>) -> PdfxStatus {
    let Ok(src) = Document::open(bytes) else { return PdfxStatus::default() };
    let text = |d: &Dict, key: &[u8]| d.get(key).map(|v| src.resolve(v)).and_then(|v| v.as_string().map(|s| s.to_text())).filter(|s| !s.is_empty());
    let version = src.trailer().get(b"Info").map(|i| src.resolve(i)).and_then(|i| i.as_dict().and_then(|d| text(d, b"GTS_PDFXVersion")));
    let output_condition =
        src_root(&src).and_then(|root| root.get(b"OutputIntents").map(|o| src.resolve(o)).and_then(|o| o.as_array().cloned())).and_then(|list| {
            list.iter().find_map(|i| {
                let d = src.resolve(i).as_dict().cloned()?;
                text(&d, b"OutputConditionIdentifier")
            })
        });
    PdfxStatus { version, output_condition }
}

/// Page tree, catalog (keeping the layer configuration), and the written file.
fn finish(src: &Document, mut doc: Document, pages_root: ObjRef, kids: Vec<Object>) -> Result<Vec<u8>, PrepressError> {
    let mut tree = Dict::new();
    tree.set(b"Type".to_vec(), Object::name("Pages"));
    tree.set(b"Count".to_vec(), Object::Int(i64::try_from(kids.len()).unwrap_or(0)));
    tree.set(b"Kids".to_vec(), Object::Array(kids));
    doc.set(pages_root, Object::Dict(tree));
    let mut cat = Dict::new();
    cat.set(b"Type".to_vec(), Object::name("Catalog"));
    cat.set(b"Pages".to_vec(), Object::Ref(pages_root));
    let layers = src_root(src).and_then(|root| root.get(b"OCProperties").cloned());
    if let Some(layers) = layers {
        cat.set(b"OCProperties".to_vec(), layers);
    }
    if let Some(intents) = src_root(src).and_then(|root| root.get(b"OutputIntents").cloned()) {
        cat.set(b"OutputIntents".to_vec(), intents);
    }
    let root = doc.add(Object::Dict(cat));
    doc.trailer_mut().set(b"Root".to_vec(), Object::Ref(root));
    doc.trailer_mut().remove(b"Info");
    if doc.trailer().contains(b"Encrypt") {
        doc.remove_encryption();
    }
    Ok(write_full(&doc, &SaveOptions::default())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_positions_follow_the_page_size_and_stay_inside_the_sheet() {
        let t = Template::from_json(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"}}"#).expect("template");
        let small = cell_rects(&t, (148.0, 210.0));
        let big = cell_rects(&t, (210.0, 297.0));
        assert_eq!(small.len(), 2);
        assert!(small[0].w < big[0].w, "a smaller page has a smaller box");
        assert!(small.iter().chain(&big).all(|r| r.x >= 0.0 && r.x + r.w <= 450.0 && r.y >= 0.0 && r.y + r.h <= 320.0));
        assert!(small[0].x < small[1].x, "the first position is on the left");
    }
}
