//! Show the presence of identifying fields without echoing paths or arguments.
use super::{Key, Result, exact, message, row};
use serde_json::Value;

pub(super) fn audit(bytes: &[u8]) -> Result<String> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let invalid = || message(Key::BrowserInvalid).to_owned();
    let meta = doc
        .get("meta")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let history = match doc.get("history") {
        None | Some(Value::Null) => &[][..],
        Some(v) => v.as_array().ok_or_else(invalid)?.as_slice(),
    };
    let mut args = 0;
    let mut paths = 0;
    let mut system = false;
    let mut compiler = false;
    let mut libraries = false;
    for item in history {
        let fields = item.as_object().ok_or_else(invalid)?;
        system |= fields.contains_key("system_id");
        compiler |= fields.contains_key("compiler_id");
        libraries |= fields.contains_key("library_versions");
        if let Some(values) = fields.get("arguments") {
            for arg in values.as_array().ok_or_else(invalid)? {
                let arg = arg.as_str().ok_or_else(invalid)?;
                let value = arg.split_once('=').map_or(arg, |(_, v)| v);
                if arg.starts_with('/')
                    || value.starts_with(['/', '\\'])
                    || value.as_bytes().get(1) == Some(&b':')
                {
                    paths += 1;
                }
                args += 1;
            }
        }
    }
    let presence = |yes| {
        message(if yes {
            Key::AuditPresent
        } else {
            Key::AuditAbsent
        })
    };
    let count = |key: &str| {
        meta.get(key)
            .and_then(Value::as_u64)
            .map_or_else(|| message(Key::AuditUnknown).to_owned(), |n| n.to_string())
    };
    let mut output = String::new();
    let mut add = |key, text: &str| row(&mut output, message(key), text);
    add(Key::AuditRecords, &history.len().to_string());
    add(Key::AuditArgs, &args.to_string());
    add(Key::AuditPaths, &paths.to_string());
    add(Key::HistorySystem, presence(system));
    add(Key::HistoryCompiler, presence(compiler));
    add(Key::HistoryLibraries, presence(libraries));
    add(
        Key::DetailCreator,
        presence(doc.get("created_by").is_some_and(|v| !v.is_null())),
    );
    add(
        Key::DetailDate,
        presence(doc.get("created_on").is_some_and(|v| !v.is_null())),
    );
    add(
        Key::AuditHeader,
        &doc.get("image_offset")
            .and_then(Value::as_u64)
            .map_or_else(|| message(Key::AuditUnknown).to_owned(), exact),
    );
    add(
        Key::AuditIds,
        &format!("{} / {}", count("uids"), count("gids")),
    );
    add(
        Key::AuditTimes,
        message(match doc.get("options").and_then(Value::as_array) {
            Some(options) if options.iter().any(|o| o == "mtime_only") => Key::AuditMtime,
            Some(_) => Key::AuditAllTimes,
            None => Key::AuditUnknown,
        }),
    );
    add(Key::ScanCaution, message(Key::PrivacyHint));
    Ok(output)
}

// A successful rewrite alone does not establish that the requested fields are gone.
pub(super) fn verify_cleanup(
    tools: &super::Tools,
    image: &std::path::Path,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    let cmd = super::DetailSection::Privacy.command(tools, image)?;
    let bytes = super::bounded_report(cmd, stop, 8 * 1024 * 1024)?
        .ok_or_else(|| message(Key::CleanupFailed).to_owned())?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    validate_clean(&doc)
}

fn validate_clean(doc: &Value) -> Result<()> {
    // When history is requested, 0.15.10 emits a null field for an empty history.
    let no_history = match doc.get("history") {
        Some(Value::Null) => true,
        Some(Value::Array(entries)) => entries.is_empty(),
        _ => false,
    };
    if doc.get("image_offset").and_then(Value::as_u64) != Some(0)
        || doc.get("created_on").is_some()
        || !no_history
    {
        return Err(message(Key::CleanupFailed).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_offset_and_explicit_empty_history_are_required_before_publication() {
        let clean = serde_json::json!({"image_offset":0,"history":null,"meta":{}});
        assert!(validate_clean(&clean).is_ok());
        assert!(audit(&serde_json::to_vec(&clean).unwrap()).is_ok());
        for dirty in [
            serde_json::json!({"image_offset":0}),
            serde_json::json!({"image_offset":10,"history":null}),
            serde_json::json!({"image_offset":0,"history":[{}]}),
            serde_json::json!({"image_offset":0,"history":null,"created_on":"yesterday"}),
        ] {
            assert!(validate_clean(&dirty).is_err());
        }
    }

    #[test]
    fn audit_counts_history_without_revealing_command_lines() {
        let data = br#"{"meta":{"uids":1,"gids":3},"history":[{"arguments":["/secret/tool","-i","--input=/secret/source"]},{"compiler_id":"internal"}],"image_offset":257}"#;
        let output = audit(data).unwrap();
        assert!(output.contains("Absolute paths in arguments\t2"));
        assert!(output.contains("History entries\t2"));
        assert!(output.contains("UID / GID table entries\t1 / 3"));
        assert!(output.contains("257 B"));
        assert!(!output.contains("secret") && !output.contains("internal"));
        assert!(audit(br#"{"meta":{},"history":"malformed"}"#).is_err());
    }
}
