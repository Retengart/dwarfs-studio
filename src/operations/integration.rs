//! Tests requiring installed DwarFS binaries.
use super::process::LIMIT;
use super::*;
#[test]
fn installed_tools_round_trip_an_image_without_overwriting_data() -> Result<()> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let source = root.path().join("input files");
    let image = root.path().join("image file.dwarfs");
    let output = root.path().join("extracted files");
    let filename = "тест файла.txt";
    fs::create_dir(&source).map_err(|e| e.to_string())?;
    fs::write(source.join(filename), b"DwarFS round trip\n").map_err(|e| e.to_string())?;
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&stop, &mut |_| {})?;
    let listing = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::List,
    }
    .run(&stop, &mut |_| {})?;
    assert!(listing.output.contains(filename));
    Operation::Inspect {
        image: image.clone(),
        mode: Inspect::Verify,
    }
    .run(&stop, &mut |_| {})?;
    let extract = || Operation::Extract {
        image: image.clone(),
        output: output.clone(),
        pattern: String::new(),
    };
    extract().run(&stop, &mut |_| {})?;
    let file = output.join(filename);
    assert_eq!(
        fs::read(&file).map_err(|e| e.to_string())?,
        b"DwarFS round trip\n"
    );
    fs::write(&file, b"existing data\n").map_err(|e| e.to_string())?;
    assert!(extract().run(&stop, &mut |_| {}).is_err());
    assert_eq!(
        fs::read(&file).map_err(|e| e.to_string())?,
        b"existing data\n"
    );
    Ok(())
}

#[test]
fn report_is_complete_even_when_preview_is_bounded()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("input");
    fs::create_dir(&source)?;
    for n in 0..400 {
        fs::write(
            source.join(format!("document-{n}.txt")),
            format!("document {n}"),
        )?;
    }
    let image = root.path().join("test.dwarfs");
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&stop, &mut |_| {})?;
    let path = root.path().join("checksums.txt");
    export(&image, Export::Sha256, &path, &stop)?;
    let text = fs::read_to_string(&path)?;
    assert!(text.len() > LIMIT);
    assert_eq!(text.lines().count(), 400);
    assert!(
        text.lines()
            .all(|line| line.split_whitespace().next().unwrap().len() == 64)
    );
    assert!(export(&image, Export::Json, &path, &stop).is_err());
    assert_eq!(fs::read_to_string(&path)?, text);
    fs::write(&image, b"broken")?;
    let bad = root.path().join("bad.json");
    assert!(export(&image, Export::Json, &bad, &stop).is_err());
    assert!(!bad.exists());
    Ok(())
}

#[test]
fn attribute_edits_reject_symlinks_and_non_user_namespaces()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("test");
    fs::write(&file, b"x")?;
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&file, &link)?;
    let edit = |path: PathBuf, name: &str, value: Option<String>| {
        Operation::EditAttribute {
            path,
            name: name.into(),
            value,
        }
        .run(&AtomicBool::new(false), &mut |_| {})
    };
    assert!(edit(link, "user.comment", Some("x".into())).is_err());
    assert!(edit(file.clone(), "security.test", Some("x".into())).is_err());
    edit(file.clone(), "user.comment", Some("test".into()))?;
    let get = Operation::Attributes {
        path: file.clone(),
        name: Some("user.comment".into()),
    }
    .run(&AtomicBool::new(false), &mut |_| {})?;
    assert_eq!(get.output, "test");
    edit(file, "user.comment", None)?;
    Ok(())
}
