//! Compare immutable snapshots from open tabs without cloning the view state.
use super::{Browser, Entry, Key, message};
use crate::operations::Report;
use std::sync::atomic::{AtomicBool, Ordering};

impl Browser {
    pub(crate) fn comparison(
        &self,
        other: &Self,
        from: String,
        to: String,
    ) -> impl FnOnce(&AtomicBool) -> Result<Report, String> + Send + use<> {
        let left = self.entries.clone();
        let right = other.entries.clone();
        move |stop| {
            let cancelled = || {
                if stop.load(Ordering::Relaxed) {
                    Err(message(Key::Cancelled).to_owned())
                } else {
                    Ok(())
                }
            };
            cancelled()?;
            let mut a: Vec<_> = left.iter().collect();
            let mut b: Vec<_> = right.iter().collect();
            for rows in [&mut a, &mut b] {
                rows.sort_unstable_by(|x, y| x.path.cmp(&y.path));
                if rows.windows(2).any(|p| p[0].path == p[1].path) {
                    return Err(message(Key::BrowserInvalid).to_owned());
                }
                cancelled()?;
            }
            let mut counts = [0usize; 4];
            let mut lines = String::new();
            let mut partial = false;
            let (mut i, mut j) = (0, 0);
            loop {
                cancelled()?;
                let (status, entry) = match (a.get(i), b.get(j)) {
                    (None, None) => break,
                    (Some(x), Some(y)) if x.path == y.path => {
                        i += 1;
                        j += 1;
                        (if same_metadata(x, y) { 3 } else { 2 }, *x)
                    }
                    (_, Some(y)) if a.get(i).is_none_or(|x| x.path > y.path) => {
                        j += 1;
                        (0, *y)
                    }
                    (Some(x), _) => {
                        i += 1;
                        (1, *x)
                    }
                    _ => unreachable!(),
                };
                counts[status] += 1;
                if status < 3 && !partial {
                    let line = format!("{} {:?}\n", ["+", "-", "~"][status], entry.path);
                    if lines.len() + line.len() > 20 * 1024 {
                        partial = true;
                    } else {
                        lines.push_str(&line);
                    }
                }
            }
            let output = format!(
                "{from:?} → {to:?}\n{}\n+ {}   - {}   ~ {}   = {}\n{lines}{}",
                message(Key::ComparisonScope),
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                if partial { "…" } else { "" }
            );
            Ok(Report {
                output,
                partial,
                details: None,
                image: None,
            })
        }
    }
}

fn same_metadata(a: &Entry, b: &Entry) -> bool {
    a.directory == b.directory
        && a.regular == b.regular
        && (a.directory || a.selectable == b.selectable)
        && a.size == b.size
        && a.modestring == b.modestring
}

#[test]
fn diff_uses_paths_not_inode_numbers_or_view_filters() {
    use super::Action;
    let mut a = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"type":"file","name":"b","size":1},{"type":"file","name":"a","inode":9},
        {"type":"file","name":"gone\nfile"}]}}"#,
    )
    .unwrap();
    let b = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"type":"file","name":"a","inode":7},{"type":"file","name":"new"},
        {"type":"file","name":"b","size":2}]}}"#,
    )
    .unwrap();
    a.update(Action::Search("nothing".into()));
    let report = a.comparison(&b, "left".into(), "right".into())(&AtomicBool::new(false)).unwrap();
    assert!(report.output.contains("+ 1   - 1   ~ 1   = 1"));
    assert!(
        report
            .output
            .ends_with("~ \"b\"\n- \"gone\\nfile\"\n+ \"new\"\n")
    );
    assert!(a.comparison(&b, String::new(), String::new())(&AtomicBool::new(true)).is_err());
}
