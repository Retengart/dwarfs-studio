//! Injected as a private test module in both temporary source trees.
use super::{Action, Browser};
use std::{
    fs,
    io::{BufReader, BufWriter, Seek, Write},
    sync::atomic::AtomicBool,
    time::Instant,
};

// Each directory contains every basename once, in a different permutation.
// The stride is coprime to both the smoke and full directory sizes.
const DIRS: usize = 16;
const STRIDE: usize = 8179;

// Keep the generated input out of the measured heap. The second tab has one
// changed file, so a no-op comparison cannot pass by reporting identical trees.
fn listing(files: usize, pad: usize, case: &str, tab: usize) -> fs::File {
    let mut file = tempfile::tempfile().unwrap();
    let mut out = BufWriter::new(&mut file);
    out.write_all(br#"{"root":{"type":"directory","inodes":["#)
        .unwrap();
    if case == "folder" {
        out.write_all(br#"{"type":"directory","name":"dir","inodes":["#)
            .unwrap();
    }
    let prefix = "x".repeat(pad);
    let width = files / DIRS;
    for i in 0..files {
        if i > 0 {
            out.write_all(b",").unwrap();
        }
        let name = if case == "shuffled" {
            let dir = i / width;
            if i % width == 0 {
                // Reverse folder names so sorting by path cannot satisfy preorder ties.
                write!(
                    out,
                    r#"{{"type":"directory","name":"dir-{:02}","inodes":["#,
                    DIRS - dir
                )
                .unwrap();
            }
            (i * STRIDE + dir) % width
        } else {
            i
        };
        let size = if tab == 1 && i == 0 { 0 } else { i + 1 };
        write!(
            out,
            r#"{{"type":"file","name":"{prefix}f-{name:08}.dat","size":{size},"inode":{i}}}"#
        )
        .unwrap();
        if case == "shuffled" && (i + 1) % width == 0 {
            out.write_all(b"]}").unwrap();
        }
    }
    if case == "folder" {
        out.write_all(b"]}").unwrap();
    }
    out.write_all(b"]}}").unwrap();
    out.flush().unwrap();
    drop(out);
    file.rewind().unwrap();
    file
}

fn sample(stage: &str, trees: &[Browser], started: Instant) {
    let elapsed = started.elapsed().as_micros();
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let kib = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let row = serde_json::json!({
        "stage": stage,
        "open_tabs": trees.len(),
        "disk_tabs": trees.iter().filter(|tree| tree.disk_backed()).count(),
        "rss_kib": kib("VmRSS:"),
        "peak_kib": kib("VmHWM:"),
        "anonymous_kib": kib("RssAnon:"),
        "elapsed_us": elapsed,
    });
    println!("\nTREE_MEMORY {row}");
}

#[test]
fn measure() {
    let number = |name| std::env::var(name).unwrap().parse::<usize>().unwrap();
    let files = number("TREE_FILES");
    let tabs = number("TREE_TABS");
    let pad = number("TREE_PAD");
    let case = std::env::var("TREE_CASE").unwrap();
    let nested = case == "folder";
    let shuffled = case == "shuffled";
    let disk = case == "forced_disk" || shuffled;
    let width = files / DIRS;
    let inverse = if shuffled {
        assert_eq!(files % DIRS, 0);
        (1..width).find(|n| n * STRIDE % width == 1).unwrap()
    } else {
        0
    };
    let stop = AtomicBool::new(false);
    let mut trees = Vec::new();
    sample("initial", &trees, Instant::now());
    for tab in 0..tabs {
        let input = BufReader::new(listing(files, pad, &case, tab));
        let start = Instant::now();
        let tree = if disk {
            Browser::parse_with_budget(input, 0).unwrap()
        } else {
            Browser::read_tree(input, &stop).unwrap()
        };
        assert_eq!(
            tree.visible_count(),
            if nested {
                1
            } else if shuffled {
                DIRS
            } else {
                files
            }
        );
        if disk {
            assert!(tree.disk_backed());
        }
        trees.push(tree);
        sample("open", &trees, start);
    }
    if nested {
        let start = Instant::now();
        trees[0].update(Action::Select(0));
        assert_eq!(trees[0].selected_count(), 1);
        let bytes = (files as u64) * (files as u64 + 1) / 2;
        assert_eq!(trees[0].selection_totals().bytes, Some(bytes));
        sample("selected", &trees, start);
        let start = Instant::now();
        assert_eq!(trees[0].unique_size_job()(&stop).unwrap(), Some(bytes));
        sample("unique", &trees, start);
        let start = Instant::now();
        trees[0].update(Action::Expand(0));
        assert_eq!(trees[0].visible_count(), files + 1);
        sample("expanded", &trees, start);
    }
    for (stage, query) in [
        ("search", "ext:dat"),
        ("size", "type:file sort:size"),
        ("name", "sort:name ext:dat"),
        ("clear", ""),
    ] {
        if stage == "name" {
            // Reset only this process's RSS high-water mark. Earlier samples
            // retain the peak from loading the tree and the preceding queries.
            fs::write("/proc/self/clear_refs", b"5").unwrap();
        }
        let start = Instant::now();
        for tree in &mut trees {
            tree.update(Action::Search(query.into()));
        }
        sample(stage, &trees, start);
        for tree in &trees {
            assert!(!tree.search_failed);
            if shuffled {
                // Compute every expected row independently without allocating a
                // second million-row index or measuring the verifier as sort work.
                assert_eq!(
                    tree.visible_count(),
                    if query.is_empty() { DIRS } else { files }
                );
                for (pos, &index) in tree.rows().iter().enumerate() {
                    let expected = match stage {
                        "clear" => pos * (width + 1),
                        "name" => {
                            let dir = pos % DIRS;
                            let name = pos / DIRS;
                            let offset = (name + width - dir) * inverse % width;
                            dir * (width + 1) + 1 + offset
                        }
                        _ => {
                            let file = if stage == "size" {
                                files - 1 - pos
                            } else {
                                pos
                            };
                            file + file / width + 1
                        }
                    };
                    assert_eq!(index as usize, expected, "{stage} row {pos}");
                }
                continue;
            }
            let first = usize::from(nested && !query.is_empty());
            let end = files + usize::from(nested);
            assert_eq!(tree.visible_count(), end - first);
            for (position, &index) in tree.rows().iter().enumerate() {
                let expected = if stage == "size" {
                    end - 1 - position
                } else {
                    first + position
                };
                assert_eq!(index as usize, expected);
            }
        }
    }
    if tabs == 2 {
        let start = Instant::now();
        let (report, files_index) =
            trees[0].comparison(&trees[1], "A".into(), "B".into(), false)(&stop).unwrap();
        assert!(report.output.contains(&format!(
            "Matching\t{}\nChanged\t1\nOnly in first\t0\nOnly in second\t0\n",
            files - 1
        )));
        sample("compare", &trees, start);
        drop(files_index);
    }
    let start = Instant::now();
    drop(trees);
    sample("closed", &[], start);
}
