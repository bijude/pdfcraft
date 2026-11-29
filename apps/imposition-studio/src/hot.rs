//! A watched folder: every PDF that lands in the incoming folder is imposed with the current settings,
//! the result goes to the finished folder, and the original is put away in `Done` (or `Problems`, with a note).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pdfcraft_engine::Session;

/// A name in `dir` that is not taken, from `stem` and `ext`: `stem.ext`, then `stem-2.ext`, `stem-3.ext`…
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2u32..).map(|n| dir.join(format!("{stem}-{n}.{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

fn impose_bytes(bytes: Vec<u8>, name: &str, template: &str) -> Result<Vec<u8>, String> {
    let mut session = Session::new();
    let id = session.open(name.to_owned(), None, Arc::new(bytes), None).map_err(|e| e.to_string())?;
    let made = session.impose_pdf(id, template).map_err(|e| e.to_string());
    session.close(id);
    made
}

/// Imposes each settled PDF in `incoming` (one not changed for `min_age`, so a file still being copied is left alone)
/// and says what happened to each, one line apiece.
pub fn process_folder(incoming: &Path, finished: &Path, template: &str, min_age: Duration) -> Vec<String> {
    let done = incoming.join("Done");
    let problems = incoming.join("Problems");
    let mut said = Vec::new();
    if let Err(e) = [finished, done.as_path(), problems.as_path()].iter().try_for_each(std::fs::create_dir_all) {
        return vec![format!("The folders could not be made: {e}")];
    }
    let Ok(entries) = std::fs::read_dir(incoming) else { return vec![format!("{} cannot be read", incoming.display())] };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")))
        .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= min_age))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
        let result = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| impose_bytes(b, &name, template));
        match result {
            Ok(sheets) => {
                let target = free_name(finished, &format!("{stem}-imposed"), "pdf");
                match std::fs::write(&target, sheets) {
                    Ok(()) => {
                        // If the original cannot be put away it would be imposed again, so say so rather than loop.
                        let away = std::fs::rename(&path, free_name(&done, &stem, "pdf"));
                        said.push(match away {
                            Ok(()) => format!("{name}: imposed"),
                            Err(e) => format!("{name}: imposed, but could not be moved to Done ({e}); it will be imposed again"),
                        });
                    }
                    Err(e) => said.push(format!("{name}: could not be saved ({e})")),
                }
            }
            Err(reason) => {
                let _ = std::fs::write(free_name(&problems, &stem, "txt"), format!("{name} could not be imposed: {reason}\n"));
                let _ = std::fs::rename(&path, free_name(&problems, &stem, "pdf"));
                said.push(format!("{name}: {reason}"));
            }
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(pages: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: String| {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
        };
        obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
        obj(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
        for _ in 0..pages {
            obj(&mut out, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> >>".into());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
        for o in &offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
        out
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("imposition-hot-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("folder");
        dir
    }

    const TEMPLATE: &str = r#"{"version":1,"sheet":{"size":[450,320]},"layout":{"kind":"saddle_stitch"}}"#;

    #[test]
    fn a_pdf_that_lands_in_the_folder_is_imposed_and_put_away_and_a_broken_one_is_set_aside_with_a_reason() {
        let root = folder("run");
        let (incoming, finished) = (root.join("in"), root.join("out"));
        std::fs::create_dir_all(&incoming).expect("in");
        std::fs::write(incoming.join("book.pdf"), pdf(8)).expect("write");
        std::fs::write(incoming.join("broken.pdf"), b"not a pdf").expect("write");
        std::fs::write(incoming.join("notes.txt"), b"ignored").expect("write");

        let said = process_folder(&incoming, &finished, TEMPLATE, Duration::ZERO);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(finished.join("book-imposed.pdf").is_file());
        assert!(incoming.join("Done").join("book.pdf").is_file() && !incoming.join("book.pdf").exists());
        assert!(incoming.join("Problems").join("broken.pdf").is_file() && incoming.join("Problems").join("broken.txt").is_file());
        assert!(incoming.join("notes.txt").is_file(), "other files are left alone");

        // A second pass finds nothing new, and a file of the same name later does not overwrite the first result.
        assert!(process_folder(&incoming, &finished, TEMPLATE, Duration::ZERO).is_empty());
        std::fs::write(incoming.join("book.pdf"), pdf(8)).expect("write");
        process_folder(&incoming, &finished, TEMPLATE, Duration::ZERO);
        assert!(finished.join("book-imposed-2.pdf").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_still_being_written_is_left_until_it_has_settled() {
        let root = folder("settle");
        let (incoming, finished) = (root.join("in"), root.join("out"));
        std::fs::create_dir_all(&incoming).expect("in");
        std::fs::write(incoming.join("new.pdf"), pdf(4)).expect("write");
        assert!(process_folder(&incoming, &finished, TEMPLATE, Duration::from_secs(3600)).is_empty());
        assert!(incoming.join("new.pdf").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
