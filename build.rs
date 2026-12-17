//! Generate typed keys from English. Only validated ASCII identifiers reach Rust source.
use fluent_syntax::{
    ast::{Entry, Expression, InlineExpression, PatternElement},
    parser,
};
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

fn main() {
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
    let mut code = String::new();
    for kind in ["Key", "PathKey", "CountKey"] {
        let group = keys.iter().filter(|(_, (k, _))| *k == kind);
        writeln!(
            code,
            "#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub(crate) enum {kind} {{"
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
