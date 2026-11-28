//! Imposing an open document with a prepress template: `Session::impose_pdf`.

use std::sync::Arc;

use crate::{EditError, Session};

/// An A4 document of `pages` pages.
fn pdf(pages: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: String| {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
    };
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
    obj(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {pages} /MediaBox [0 0 595 842] >>", kids.join(" ")));
    for _ in 0..pages {
        obj(&mut out, "<< /Type /Page /Parent 2 0 R >>".into());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

const BOOKLET: &str = r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"}}"#;

#[test]
fn a_booklet_has_two_sides_for_every_four_pages() {
    let mut s = Session::new();
    let id = s.open("in.pdf", None, Arc::new(pdf(12)), None).unwrap();
    let sheets = s.impose_pdf(id, BOOKLET).unwrap();
    let out = s.open("sheets.pdf", None, Arc::new(sheets), None).unwrap();
    assert_eq!(s.get(out).unwrap().info.pages.len(), 6);
    assert_eq!(s.get(id).unwrap().info.pages.len(), 12, "the source is not changed");
}

#[test]
fn a_template_that_cannot_be_read_is_reported_not_imposed() {
    let mut s = Session::new();
    let id = s.open("in.pdf", None, Arc::new(pdf(4)), None).unwrap();
    assert!(matches!(s.impose_pdf(id, "{ not json"), Err(EditError::Print(_))));
    assert!(matches!(s.impose_pdf(id, r#"{"version":9}"#), Err(EditError::Print(_))));
}
