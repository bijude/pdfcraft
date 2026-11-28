//! `doc_impose` through the tool table: a template turns a document into press sheets.

use pdfcraft_automation::{Automation, Content};
use serde_json::{Value, json};

fn tool(a: &mut Automation, name: &str, args: Value) -> Value {
    match a.call(name, &args).unwrap().remove(0) {
        Content::Json(value) => value,
        other => panic!("expected JSON: {other:?}"),
    }
}

/// An A4 document of `pages` pages, written with correct offsets.
fn pdf(pages: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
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

fn open(a: &mut Automation, path: &str) -> u64 {
    tool(a, "doc_open", json!({ "path": path }))["doc"].as_u64().unwrap()
}

#[test]
fn a_booklet_template_makes_two_sides_per_sheet() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.pdf"), pdf(12)).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let doc = open(&mut a, "in.pdf");
    let template =
        json!({ "version": 1, "sheet": { "size": [450, 320] }, "layout": { "kind": "saddle_stitch" }, "marks": { "crop": "outside", "fold": true } });
    let r = tool(&mut a, "doc_impose", json!({ "doc": doc, "template": template, "path": "out.pdf" }));
    assert!(r["bytes"].as_u64().unwrap() > 0);
    let sheets = open(&mut a, "out.pdf");
    let info = tool(&mut a, "doc_info", json!({ "doc": sheets }));
    assert_eq!(info["document"]["pages"].as_u64(), Some(6), "12 pages fold into 3 sheets, two sides each: {info}");
}

#[test]
fn a_template_given_as_json_text_works_too() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.pdf"), pdf(4)).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let doc = open(&mut a, "in.pdf");
    let text = r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"sequential","cols":2,"rows":1}}"#;
    tool(&mut a, "doc_impose", json!({ "doc": doc, "template": text, "path": "out.pdf" }));
    assert!(dir.path().join("out.pdf").is_file());
}

#[test]
fn a_bad_template_is_an_error_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.pdf"), pdf(4)).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let doc = open(&mut a, "in.pdf");
    for template in [json!({ "version": 2 }), json!({ "version": 1, "sheet": { "size": [1, 1] }, "layout": { "kind": "nope" } }), json!(5)] {
        let result = a.call("doc_impose", &json!({ "doc": doc, "template": template, "path": "out.pdf" }));
        assert!(result.is_err(), "{template}");
    }
    assert!(!dir.path().join("out.pdf").exists());
}

#[test]
fn the_output_stays_inside_the_root() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.pdf"), pdf(4)).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let doc = open(&mut a, "in.pdf");
    let template = json!({ "version": 1, "sheet": { "size": [450, 320] }, "layout": { "kind": "saddle_stitch" } });
    assert!(a.call("doc_impose", &json!({ "doc": doc, "template": template, "path": "../escaped.pdf" })).is_err());
}

#[test]
fn a_folder_batch_imposes_every_pdf_and_needs_a_template() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("hot")).unwrap();
    std::fs::write(dir.path().join("hot/a.pdf"), pdf(12)).unwrap();
    std::fs::write(dir.path().join("hot/b.pdf"), pdf(4)).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let template = json!({ "version": 1, "sheet": { "size": [450, 320] }, "layout": { "kind": "saddle_stitch" } });
    let r = tool(&mut a, "doc_batch", json!({ "paths": ["hot"], "steps": ["impose"], "out_dir": "sheets", "template": template }));
    assert_eq!((r["completed"].as_u64(), r["failed"].as_u64()), (Some(2), Some(0)), "{r}");
    let doc = open(&mut a, "sheets/a.pdf");
    let info = tool(&mut a, "doc_info", json!({ "doc": doc }));
    assert_eq!(info["document"]["pages"].as_u64(), Some(6), "{info}");
    assert!(a.call("doc_batch", &json!({ "paths": ["hot"], "steps": ["impose"], "out_dir": "other" })).is_err(), "impose without a template");
    assert!(a.call("doc_batch", &json!({ "paths": ["hot"], "steps": ["optimize"], "out_dir": "other", "template": template })).is_err());
}
