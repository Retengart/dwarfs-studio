//! Injected as a private test module in both temporary source trees.
use super::{Action, Browser};
use std::{
    fs,
    io::{BufReader, BufWriter, Seek, Write},
    sync::atomic::AtomicBool,
    time::Instant,
};

// Keep the generated input out of the measured heap. The second tab has one
// changed file, so a no-op comparison cannot pass by reporting identical trees.
fn listing(files: usize, pad: usize, nested: bool, tab: usize) -> fs::File {
    let mut file = tempfile::tempfile().unwrap();
    let mut out = BufWriter::new(&mut file);
    out.write_all(br#"{"root":{"type":"directory","inodes":["#)
        .unwrap();
    if nested {
        out.write_all(br#"{"type":"directory","name":"dir","inodes":["#)
            .unwrap();
    }
    let prefix = "x".repeat(pad);
    for i in 0..files {
        if i > 0 {
            out.write_all(b",").unwrap();
        }
        let size = if tab == 1 && i == 0 { 0 } else { i + 1 };
        write!(
            out,
            r#"{{"type":"file","name":"{prefix}f-{i:08}.dat","size":{size},"inode":{i}}}"#
        )
        .unwrap();
    }
    if nested {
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
    let stop = AtomicBool::new(false);
    let mut trees = Vec::new();
    sample("initial", &trees, Instant::now());
    for tab in 0..tabs {
        let input = BufReader::new(listing(files, pad, nested, tab));
        let start = Instant::now();
        let tree = if case == "forced_disk" {
            Browser::parse_with_budget(input, 0).unwrap()
        } else {
            Browser::read_tree(input, &stop).unwrap()
        };
        assert_eq!(tree.visible_count(), if nested { 1 } else { files });
        if case == "forced_disk" {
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
        let start = Instant::now();
        for tree in &mut trees {
            tree.update(Action::Search(query.into()));
        }
        sample(stage, &trees, start);
        for tree in &trees {
            assert!(!tree.search_failed);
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
