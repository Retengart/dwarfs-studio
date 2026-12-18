//! Generate typed keys from English. Only validated ASCII identifiers reach Rust source.
use fluent_syntax::{
    ast::{Entry, Expression, InlineExpression, PatternElement},
    parser,
};
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

#[cfg(feature = "bundled")]
fn embed_universal() {
    use std::process::Command;

    assert_eq!(
        env::var("TARGET").unwrap(),
        "x86_64-unknown-linux-gnu",
        "the pinned Universal binary targets Linux x86-64"
    );
    println!("cargo:rerun-if-env-changed=DWARFS_UNIVERSAL");
    let source = PathBuf::from(env::var_os("DWARFS_UNIVERSAL").expect(
        "set DWARFS_UNIVERSAL to the extracted Linux payload or run mise run build:bundled",
    ));
    println!("cargo:rerun-if-changed={}", source.display());
    let payload = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("dwarfs-universal");
    fs::copy(source, &payload).expect("copy DwarFS Universal payload");
    let hash = Command::new("sha256sum")
        .arg(&payload)
        .output()
        .expect("run sha256sum");
    assert!(
        hash.status.success()
            && hash
                .stdout
                .starts_with(b"bc2dd2a87c588473016bb493be70a8909903d8163ae23353580f2fe22dbfd60f "),
        "unexpected DwarFS Universal payload, expected v0.15.10 Linux x86-64"
    );
}

// Keep established public variants stable. Additional Weblate catalogs need no UI changes.
fn languages() -> String {
    println!("cargo:rerun-if-changed=locales");
    let mut tags = BTreeMap::new();
    for dir in fs::read_dir("locales").expect("locale directory") {
        let path = dir.unwrap().path();
        if !path.join("messages.ftl").is_file() {
            continue;
        }
        let name = path.file_name().unwrap().to_str().expect("UTF-8 locale");
        let tag = name.replace('_', "-").to_ascii_lowercase();
        assert!(
            tag.split('-')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())),
            "invalid locale {name}"
        );
        assert!(
            tags.insert(tag, name.to_owned()).is_none(),
            "duplicate locale {name}"
        );
    }
    let mut source = String::from("catalogs! {\n#[default]\n");
    for (tag, variant) in [("en", "English"), ("de", "German"), ("ru", "Russian")] {
        let dir = tags.remove(tag).expect("missing built-in catalog");
        writeln!(source, "{variant} => ({tag:?},{dir:?}),").unwrap();
    }
    for (i, (tag, dir)) in tags.into_iter().enumerate() {
        writeln!(source, "Locale{i} => ({tag:?},{dir:?}),").unwrap();
    }
    source.push_str("}\n");
    source
}

fn main() {
    #[cfg(feature = "bundled")]
    embed_universal();

    let source = "locales/en/messages.ftl";
    println!("cargo:rerun-if-changed={source}");
    let ftl = fs::read_to_string(source).expect("English messages");
    let catalog = parser::parse(ftl.as_str()).expect("invalid English Fluent catalog");
    let mut keys = BTreeMap::new();
    for entry in catalog.body {
        let Entry::Message(msg) = entry else { continue };
        let id = msg.id.name;
        let mut variant = String::new();
        for word in id.split('-') {
            assert!(
                word.starts_with(|c: char| c.is_ascii_lowercase())
                    && word
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
                "invalid Fluent ID {id}"
            );
            variant.push_str(&word[..1].to_ascii_uppercase());
            variant.push_str(&word[1..]);
        }
        let mut kind = "Key";
        for elem in msg.value.expect("missing translation").elements {
            if let PatternElement::Placeable { expression } = elem {
                let var = match expression {
                    Expression::Inline(InlineExpression::VariableReference { id }) => id.name,
                    Expression::Select {
                        selector: InlineExpression::VariableReference { id },
                        ..
                    } => id.name,
                    _ => panic!("unsupported Fluent expression in {id}"),
                };
                let group = match var {
                    "path" => "PathKey",
                    "count" => "CountKey",
                    _ => panic!("unknown variable {var} in {id}"),
                };
                assert!(kind == "Key" || kind == group, "mixed arguments in {id}");
                kind = group;
            }
        }
        assert!(
            keys.insert(id, (kind, variant)).is_none(),
            "duplicate key {id}"
        );
    }
    let mut code = languages();
    for kind in ["Key", "PathKey", "CountKey"] {
        let group = keys.iter().filter(|(_, (k, _))| *k == kind);
        writeln!(
            code,
            "#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum {kind} {{"
        )
        .unwrap();
        for (_, (_, v)) in group.clone() {
            writeln!(code, "{v},").unwrap();
        }
        writeln!(
            code,
            "}} impl {kind} {{ fn id(self)->&'static str {{ match self {{"
        )
        .unwrap();
        for (id, (_, v)) in group {
            writeln!(code, "Self::{v}=>{id:?},").unwrap();
        }
        code.push_str("} } }\n");
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("keys.rs"),
        code,
    )
    .unwrap();
}
