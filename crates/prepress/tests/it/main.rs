//! Imposing a real PDF: page order on the sheets, sheet size, and rejected input.

use std::sync::Arc;

use pdfcraft_cos::{DecodeBudget, Document};
use pdfcraft_prepress::{impose, pdfx_status, template::Template};

/// An A4 source whose page `i` draws the text `i`, written by hand with correct offsets.
fn source(pages: usize) -> Vec<u8> {
    source_sized(&vec![(595, 842); pages])
}

/// A source with one page per entry, each of the given size in points.
fn source_sized(sizes: &[(u32, u32)]) -> Vec<u8> {
    let pages = sizes.len();
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: String| {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
    };
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    obj(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
    obj(&mut out, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for (i, (w, h)) in sizes.iter().enumerate() {
        obj(
            &mut out,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + i * 2),
        );
        let c = format!("BT /F1 40 Tf 100 400 Td ({}) Tj ET", i + 1);
        obj(&mut out, format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

fn template(json: &str) -> Template {
    Template::from_json(json).expect("template")
}

/// Source page numbers drawn on each output page, in drawing order (from the `/P<n> Do` calls).
fn drawn(pdf: Vec<u8>) -> Vec<Vec<usize>> {
    let doc = Document::open(Arc::new(pdf)).expect("output opens");
    pdfcraft_model::pages(&doc)
        .iter()
        .map(|p| {
            let contents = p.dict.get(b"Contents").expect("contents");
            let mut text = Vec::new();
            for d in DecodeBudget::page().decode_contents(&doc, contents).into_iter().flatten() {
                text.extend(d);
            }
            let text = String::from_utf8_lossy(&text).into_owned();
            text.split("/P").skip(1).filter_map(|s| s.split_whitespace().next()?.parse::<usize>().ok().map(|i| i + 1)).collect()
        })
        .collect()
}

const BOOKLET: &str = r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"}}"#;

#[test]
fn booklet_puts_the_last_page_beside_the_first() {
    let src = Document::open(Arc::new(source(12))).expect("source opens");
    let out = impose(&src, &template(BOOKLET)).expect("imposes");
    let sheets = drawn(out);
    assert_eq!(sheets.len(), 6, "3 sheets, two sides each");
    assert_eq!(sheets[0], vec![12, 1]);
    assert_eq!(sheets[1], vec![2, 11]);
}

#[test]
fn a_bound_book_is_folded_in_sections() {
    let t = template(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch","section_pages":8}}"#);
    let src = Document::open(Arc::new(source(16))).expect("source opens");
    let sheets = drawn(impose(&src, &t).expect("imposes"));
    assert_eq!(sheets.len(), 8, "two sections of one sheet, two sides each");
    assert_eq!(sheets[0], vec![8, 1]);
    assert_eq!(sheets[4], vec![16, 9], "the second section starts again from its own first page");
}

#[test]
fn a_section_size_that_is_not_a_multiple_of_four_is_refused() {
    let bad = r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch","section_pages":6}}"#;
    assert!(Template::from_json(bad).is_err());
}

/// The text of every page's content stream, for looking at the marks drawn.
fn streams(bytes: Vec<u8>) -> Vec<String> {
    let doc = Document::open(Arc::new(bytes)).expect("output opens");
    pdfcraft_model::pages(&doc)
        .iter()
        .map(|p| {
            let contents = p.dict.get(b"Contents").expect("contents");
            let bytes: Vec<u8> = DecodeBudget::page().decode_contents(&doc, contents).into_iter().flatten().flatten().collect();
            String::from_utf8_lossy(&bytes).into_owned()
        })
        .collect()
}

#[test]
fn marks_take_their_colour_and_only_the_chosen_side() {
    let t = template(
        r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"},"marks":{"crop":"outside","fold":true,"color":[1,0,0.5],"weight":1,"sides":"front"}}"#,
    );
    let src = Document::open(Arc::new(source(8))).expect("source opens");
    let s = streams(impose(&src, &t).expect("imposes"));
    assert!(s[0].contains("1 0 0.5 RG"), "the front carries the coloured marks");
    assert!(!s[1].contains(" RG"), "the back carries none");
}

#[test]
fn page_numbers_and_sheet_labels_are_drawn_where_asked() {
    let t = template(
        r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"sequential","cols":2,"rows":1},"elements":[{"text":"p{page}","scope":"page"},{"text":"{sheet}/{sheets}","sides":"front"}]}"#,
    );
    let src = Document::open(Arc::new(source(4))).expect("source opens");
    let s = streams(impose(&src, &t).expect("imposes"));
    assert_eq!(s.len(), 2);
    assert!(s[0].contains("(p1) Tj") && s[0].contains("(p2) Tj") && s[0].contains("(1/2) Tj"));
    assert!(s[1].contains("(p3) Tj") && s[1].contains("(2/2) Tj"));
}

#[test]
fn pages_of_different_sizes_are_refused_unless_asked_for() {
    let src = Document::open(Arc::new(source_sized(&[(595, 842), (420, 595), (595, 842)]))).expect("source opens");
    let plain = template(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"sequential","cols":2,"rows":1}}"#);
    assert!(impose(&src, &plain).is_err());
    let shrink = template(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"sequential","cols":2,"rows":1,"mixed_sizes":"scale"}}"#);
    let out = drawn(impose(&src, &shrink).expect("imposes"));
    assert_eq!(out[0], vec![1, 2]);
}

/// One A4 page carrying a note whose appearance is a filled square.
fn page_with_a_note() -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: &str| {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
    };
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut out, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(&mut out, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R /Annots [5 0 R] >>");
    obj(&mut out, "<< /Length 0 >>\nstream\n\nendstream");
    obj(&mut out, "<< /Type /Annot /Subtype /Square /Rect [100 100 200 200] /AP << /N 6 0 R >> >>");
    let ap = "0 0 1 rg 0 0 10 10 re f";
    obj(&mut out, &format!("<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length {} >>\nstream\n{ap}\nendstream", ap.len()));
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[test]
fn comments_and_form_fields_are_drawn_on_the_sheet_only_when_kept() {
    let src = Document::open(Arc::new(page_with_a_note())).expect("source opens");
    let json = |mode: &str| {
        format!(r#"{{"version":1,"sheet":{{"size":[450,320]}},"layout":{{"kind":"sequential","cols":2,"rows":1,"annotations":"{mode}"}}}}"#)
    };
    let page_text = |mode: &str| {
        let out = Document::open(Arc::new(impose(&src, &template(&json(mode))).expect("imposes"))).expect("opens");
        // The sheet draws the source page as the form /P0; read what that form draws.
        let sheet = pdfcraft_model::pages(&out).into_iter().next().expect("a sheet");
        let res = sheet.dict.get(b"Resources").and_then(|r| r.as_dict().cloned()).expect("resources");
        let xo = res.get(b"XObject").and_then(|x| x.as_dict().cloned()).expect("xobjects");
        let form = xo.get(b"P0").and_then(pdfcraft_cos::Object::as_ref).expect("form");
        match &*out.get(form) {
            pdfcraft_cos::Object::Stream(s) => String::from_utf8_lossy(&s.decoded().expect("decodes")).into_owned(),
            _ => String::new(),
        }
    };
    assert!(page_text("keep").contains("/An0 Do"), "the note is drawn inside the page's form");
    assert!(!page_text("discard").contains("/An0 Do"));
}

#[test]
fn turning_every_page_a_quarter_makes_cells_taller_than_wide_and_a_turn_asked_twice_is_a_half() {
    let src = Document::open(Arc::new(source(2))).expect("source opens");
    let json = |r: u32| format!(r#"{{"version":1,"sheet":{{"size":[450,320]}},"layout":{{"kind":"sequential","cols":2,"rows":1,"rotate":{r}}}}}"#);
    // Two A4 pages side by side fit 450 mm wide; on their side (297 mm each) they no longer do.
    assert!(impose(&src, &template(&json(0))).is_ok());
    assert!(impose(&src, &template(&json(180))).is_ok());
    let err = impose(&src, &template(&json(90))).expect_err("two pages on their side are too wide for the sheet");
    assert!(err.to_string().contains("do not fit"), "{err}");
    assert!(Template::from_json(&json(45)).is_err());
}

/// One page that declares PDF/X and carries an output intent.
fn print_ready_source() -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: &str| {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
    };
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R /OutputIntents [4 0 R] >>");
    obj(&mut out, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(&mut out, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> >>");
    obj(&mut out, "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (FOGRA39) >>");
    obj(&mut out, "<< /GTS_PDFXVersion (PDF/X-1a:2001) >>");
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[test]
fn the_print_standard_a_file_declares_is_read_and_its_output_intent_survives_imposing() {
    let bytes = print_ready_source();
    let status = pdfx_status(Arc::new(bytes.clone()));
    assert_eq!(status.version.as_deref(), Some("PDF/X-1a:2001"));
    assert_eq!(status.output_condition.as_deref(), Some("FOGRA39"));
    assert_eq!(pdfx_status(Arc::new(source(1))), pdfcraft_prepress::PdfxStatus::default());

    let src = Document::open(Arc::new(bytes)).expect("source opens");
    let out = Document::open(Arc::new(
        impose(&src, &template(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"}}"#)).expect("imposes"),
    ))
    .expect("output opens");
    let root = out.trailer().get(b"Root").and_then(|r| out.resolve(r).as_dict().cloned()).expect("catalog");
    assert!(root.contains(b"OutputIntents"), "the colour condition travels with the sheets");
}

#[test]
fn the_gap_down_is_kept_apart_from_the_gap_across() {
    // Two rows of A4 are 594 mm tall; a 40 mm gap between them still fits 640 mm, a 50 mm one does not,
    // while the same 50 mm between columns would be no concern for the height.
    let t = |down: u32| {
        template(&format!(
            r#"{{"version":1,"sheet":{{"size":[430,640],"margin":0}},"layout":{{"kind":"sequential","cols":2,"rows":2}},"gutter":0,"gutter_down":{down}}}"#
        ))
    };
    let src = Document::open(Arc::new(source(4))).expect("source opens");
    assert!(impose(&src, &t(40)).is_ok());
    assert!(impose(&src, &t(50)).is_err());
    assert!(Template::from_json(r#"{"version":1,"sheet":{"size":[300,300]},"layout":{"kind":"sequential"},"gutter_down":-1}"#).is_err());
}

#[test]
fn every_source_page_is_placed_exactly_once() {
    let src = Document::open(Arc::new(source(10))).expect("source opens");
    let sheets = drawn(impose(&src, &template(BOOKLET)).expect("imposes"));
    let mut all: Vec<usize> = sheets.into_iter().flatten().collect();
    all.sort_unstable();
    assert_eq!(all, (1..=10).collect::<Vec<_>>(), "10 pages pad to 12 with blanks; none is dropped or repeated");
}

#[test]
fn an_empty_override_removes_that_page_from_its_sheet() {
    let t = template(
        r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"},"overrides":[{"side":"front","sheet":1,"cell":1,"page":"empty"}]}"#,
    );
    let src = Document::open(Arc::new(source(8))).expect("source opens");
    let sheets = drawn(impose(&src, &t).expect("imposes"));
    assert_eq!(sheets[0], vec![8], "page 1 was emptied");
}

#[test]
fn step_and_repeat_fits_more_than_one_copy() {
    let t = template(r#"{"version":1,"sheet":{"size":[450,320],"margin":10},"layout":{"kind":"step_repeat"},"gutter":5}"#);
    let src = Document::open(Arc::new(source(1))).expect("source opens");
    let sheets = drawn(impose(&src, &t).expect("imposes"));
    assert_eq!(sheets.len(), 1);
    assert!(sheets[0].len() > 1, "an A4 page repeats on a 450x320 sheet");
}

#[test]
fn a_page_larger_than_the_sheet_is_refused_with_a_reason() {
    let t = template(r#"{"version":1,"sheet":{"size":[100,100]},"layout":{"kind":"step_repeat"}}"#);
    let src = Document::open(Arc::new(source(1))).expect("source opens");
    let err = impose(&src, &t).expect_err("does not fit");
    assert!(err.to_string().contains("does not fit"), "{err}");
}

#[test]
fn an_override_naming_a_missing_page_is_refused() {
    let t = template(r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"},"overrides":[{"cell":0,"page":99}]}"#);
    let src = Document::open(Arc::new(source(4))).expect("source opens");
    assert!(impose(&src, &t).is_err());
}
