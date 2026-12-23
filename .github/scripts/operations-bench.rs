// Included only in the temporary benchmark checkout.
use super::*;
use std::time::Instant;

#[test]
fn measure() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?;
    let image = root.join("archive.dwarfs");
    let restored = root.join("restored");
    let files: u64 = std::env::var("BENCH_FILES")?.parse()?;
    let operation = std::env::var("BENCH_OPERATION")?;
    let mut tools = Tools::default();
    tools.options.verify_pack = true;
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let elapsed = match operation.as_str() {
        "pack" => {
            let report = Operation::Pack {
                source: root.join("source"),
                output: image.clone(),
                level: 1,
            }
            .run(&tools, &stop, &mut |_| {})?;
            let elapsed = start.elapsed();
            assert!(matches!(report.publication, Some(Publication::Image(path)) if path == image));
            elapsed
        }
        "extract" => {
            let report = Operation::Extract {
                image,
                output: restored,
                pattern: String::new(),
            }
            .run(&tools, &stop, &mut |_| {})?;
            let elapsed = start.elapsed();
            assert!(matches!(
                report.publication,
                Some(Publication::Extraction { .. })
            ));
            elapsed
        }
        "compare" => {
            let (report, _index) = compare_content(tools, &image, &restored, None, &stop)?;
            let elapsed = start.elapsed();
            assert!(report.output.contains(&format!(
                "Matching\t{}\nChanged\t1\nOnly in first\t1\nOnly in second\t1\n",
                files - 2
            )));
            for row in [
                "Changed\tdata/0.bin ",
                "Only in first\tdata/1.bin ",
                "Only in second\tnew.bin ",
            ] {
                assert!(report.output.contains(row));
            }
            elapsed
        }
        "duplicates" => {
            let report = duplicates::find(&tools, &image, &stop)?;
            let elapsed = start.elapsed();
            assert_eq!(report.details, Some(ReportView::Duplicates));
            let groups = files / 4;
            for (key, value) in [
                (Key::DupeGroups, groups.to_string()),
                (Key::DupeCopies, groups.to_string()),
                (Key::DupeBytes, exact(groups * 8192)),
            ] {
                assert!(
                    report
                        .output
                        .lines()
                        .any(|line| line == format!("{}\t{value}", message(key)))
                );
            }
            elapsed
        }
        _ => panic!("unknown benchmark"),
    };
    println!("OPERATIONS_US {}", elapsed.as_micros());
    Ok(())
}
