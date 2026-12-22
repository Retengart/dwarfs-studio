//! Present a bounded set of image properties without exposing creation command lines.
use super::{Key, Report, Result, Tools, message};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

#[derive(Deserialize)]
struct Version {
    major: u64,
    minor: u64,
    header: Option<u64>,
}

#[derive(Deserialize)]
struct Block {
    compression: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Summary {
    #[serde(default)]
    sections: Vec<Block>,
    version: Version,
    created_by: Option<String>,
    created_on: Option<String>,
    original_filesystem_size: u64,
    compressed_block_size: Option<u64>,
    uncompressed_block_size: Option<u64>,
    compressed_metadata_size: Option<u64>,
    uncompressed_metadata_size: Option<u64>,
    block_size: Option<u64>,
    block_count: Option<u64>,
    inode_count: Option<u64>,
    image_offset: Option<u64>,
    time_resolution: Option<f64>,
    preferred_path_separator: Option<String>,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    options: Vec<String>,
}

fn compressed(bytes: u64, original: Option<u64>) -> String {
    match original {
        Some(n) if n > 0 => format!("{}  ({:.2}%)", exact(bytes), 100. * bytes as f64 / n as f64),
        _ => exact(bytes),
    }
}

pub(crate) fn exact(bytes: u64) -> String {
    if bytes < 1024 {
        return size(bytes);
    }
    format!("{} ({bytes} B)", size(bytes))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetailSection {
    Overview,
    Compression,
    Metadata,
    Sections,
    History,
    Privacy,
    Json,
}

impl DetailSection {
    pub(super) fn args(self, cmd: &mut std::process::Command) {
        if !matches!(self, Self::Metadata | Self::Sections) {
            cmd.arg("--json");
        }
        let detail = match self {
            Self::Overview => "1",
            Self::Compression => "version,metadata_summary,section_details",
            Self::Metadata => "frozen_analysis,metadata_details",
            Self::Sections => "section_details",
            Self::History => "history",
            Self::Privacy => "version,metadata_summary,metadata_details,history",
            Self::Json => "3",
        };
        cmd.arg(format!("--detail={detail}"));
    }

    pub(super) fn command(self, tools: &Tools, image: &Path) -> Result<std::process::Command> {
        let mut cmd = super::sandbox(tools, super::DWARFSCK, image, None)?;
        cmd.env("TZ", "UTC");
        super::inspect_input(&mut cmd, tools, Path::new("/input.dwarfs"))?;
        self.args(&mut cmd);
        Ok(cmd)
    }

    pub(crate) fn load(self, tools: &Tools, image: &Path, stop: &AtomicBool) -> Result<Report> {
        let cmd = self.command(tools, image)?;
        let bytes = super::bounded_report(cmd, stop, 8 * 1024 * 1024)?
            .ok_or_else(|| message(Key::DetailLimit).to_owned())?;
        let output = match self {
            Self::Overview | Self::Compression => summary(image, &bytes, self)?,
            Self::Metadata | Self::Sections => {
                text_rows(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
            }
            Self::Json => json_text(bytes)?,
            Self::Privacy => {
                let mut output = super::audit::audit(&bytes)?;
                if tools.options.offset()?.is_some() {
                    row(
                        &mut output,
                        message(Key::PrivacyCopy),
                        message(Key::AuditOffset),
                    );
                }
                output
            }
            Self::History => history(&serde_json::from_slice(&bytes).map_err(|e| e.to_string())?),
        };
        Ok(Report {
            partial: false,
            publication: None,
            output,
            details: Some(super::ReportView::Image(self)),
        })
    }
}

fn json_text(bytes: Vec<u8>) -> Result<String> {
    if bytes.len() > 256 * 1024 {
        // Validate without allocating a Value tree or a potentially much larger pretty print.
        serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).map_err(|e| e.to_string())?;
        return String::from_utf8(bytes).map_err(|e| e.to_string());
    }
    let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&json).map_err(|e| e.to_string())
}

// One row per line for the same filtering and clipboard semantics as the log.
pub(crate) fn row(out: &mut String, label: &str, value: &str) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&label.replace(char::is_control, " "));
    out.push('\t');
    out.push_str(&value.replace(char::is_control, " "));
}

// Keep unknown fields as JSON. Escape controls before building searchable TSV rows.
fn history_field(out: &mut String, number: usize, key: &str, value: &serde_json::Value) {
    let mut add = |name: &str, data: &serde_json::Value| {
        let text = match data.as_str() {
            Some(s) if !s.is_empty() && !s.contains(char::is_control) => s.to_owned(),
            _ => data.to_string(),
        };
        row(out, &format!("#{number}  {name}"), &text);
    };
    match key {
        "compiler_id" => add(message(Key::HistoryCompiler), value),
        "system_id" => add(message(Key::HistorySystem), value),
        "arguments"
            if value
                .as_array()
                .is_some_and(|a| (1..=64).contains(&a.len())) =>
        {
            add(message(Key::HistoryTool), &value[0]);
            for i in 1..value.as_array().unwrap().len() {
                add(&format!("{} {i}", message(Key::HistoryArgument)), &value[i]);
            }
        }
        "timestamp" | "libdwarfs_version" if value.as_object().is_some_and(|o| !o.is_empty()) => {
            for (field, data) in value.as_object().unwrap() {
                let name = match (key, field.as_str()) {
                    ("timestamp", "local") => message(Key::HistoryTime).to_owned(),
                    ("timestamp", _) => format!("timestamp.{field}"),
                    _ => format!("DwarFS {field}"),
                };
                add(&name, data);
            }
        }
        "library_versions" => {
            let libs = value.as_array().and_then(|a| match a.as_slice() {
                [group] if group.is_array() => group.as_array(),
                _ => Some(a),
            });
            if let Some(items) = libs.filter(|a| !a.is_empty() && a.iter().all(|v| v.is_string())) {
                let list = items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                add(
                    message(Key::HistoryLibraries),
                    &serde_json::Value::String(list),
                );
            } else {
                add(key, value);
            }
        }
        _ => row(out, &format!("#{number}  {key}"), &value.to_string()),
    }
}

fn history(json: &serde_json::Value) -> String {
    let mut out = String::new();
    if let Some(entries) = json.get("history").and_then(|v| v.as_array()) {
        for (i, entry) in entries.iter().enumerate() {
            if let Some(fields) = entry.as_object() {
                for (key, value) in fields {
                    history_field(&mut out, i + 1, key, value);
                }
            } else {
                row(&mut out, &(i + 1).to_string(), &entry.to_string());
            }
        }
    }
    if out.is_empty() {
        row(
            &mut out,
            message(Key::DetailHistory),
            message(Key::DetailNoHistory),
        );
    }
    out
}

// CLI JSON omits section offsets and the frozen metadata memory breakdown.
// Keep unrecognised lines visible if the tool changes its text format.
fn text_rows(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("SECTION ")
            && let Some((key, value)) = line.split_once(", ")
        {
            row(&mut out, key, value);
        } else if let Some((key, value)) = line.split_once(": ") {
            row(&mut out, key, value);
        } else if let Some((left, right)) = line.split_once(" bytes")
            && let Some((i, separator)) = left.char_indices().rfind(|(_, c)| !c.is_ascii_digit())
            && i + separator.len_utf8() < left.len()
        {
            let (field, n) = left.split_at(i + separator.len_utf8());
            row(
                &mut out,
                field.trim_end_matches(|c: char| c == '.' || c.is_whitespace()),
                &format!("{n} B  {}", right.trim()),
            );
        } else {
            row(&mut out, line, "");
        }
    }
    out
}

fn summary(image: &Path, bytes: &[u8], section: DetailSection) -> Result<String> {
    let s: Summary = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut add = |key, value: String| {
        if !value.is_empty() {
            row(&mut out, message(key), &value);
        }
    };
    add(Key::FieldImage, image.display().to_string());
    if section == DetailSection::Overview {
        let v = &s.version;
        add(
            Key::DetailVersion,
            format!("DwarFS {}.{}", v.major, v.minor),
        );
        add(Key::DetailOriginal, exact(s.original_filesystem_size));
    } else {
        let mut counts = BTreeMap::new();
        for block in s.sections {
            if block.kind == "BLOCK" {
                *counts.entry(block.compression).or_insert(0usize) += 1;
            }
        }
        add(
            Key::DetailAlgorithms,
            counts
                .into_iter()
                .map(|(name, n)| format!("{name} ({n})"))
                .collect::<Vec<_>>()
                .join(", "),
        );
        if let Some(n) = s.compressed_block_size {
            add(
                Key::DetailCompressed,
                compressed(n, s.uncompressed_block_size),
            );
        }
        if let Some(n) = s.uncompressed_block_size {
            add(Key::DetailData, exact(n));
        }
        if let Some(n) = s.block_size {
            add(Key::DetailBlockSize, exact(n));
        }
        if let Some(n) = s.block_count {
            add(Key::DetailBlocks, n.to_string());
        }
        if let Some(n) = s.compressed_metadata_size {
            add(
                Key::DetailPackedMetadata,
                compressed(n, s.uncompressed_metadata_size),
            );
        }
        if let Some(n) = s.uncompressed_metadata_size {
            add(Key::DetailMetadata, exact(n));
        }
        return Ok(out);
    }
    if let Some(n) = s.inode_count {
        add(Key::DetailInodes, n.to_string());
    }
    if let Some(n) = s.version.header {
        add(Key::DetailHeader, n.to_string());
    }
    if let Some(n) = s.image_offset {
        add(Key::AdvOffset, n.to_string());
    }
    if let Some(n) = s.time_resolution {
        add(Key::DetailTime, n.to_string());
    }
    if let Some(value) = s.created_by {
        add(Key::DetailCreator, value);
    }
    if let Some(value) = s.created_on {
        add(Key::DetailDate, value.replace('T', " "));
    }
    add(Key::DetailFeatures, s.features.join(", "));
    add(Key::DetailOptions, s.options.join(", "));
    if let Some(value) = s.preferred_path_separator {
        add(Key::DetailSeparator, value);
    }
    Ok(out)
}

pub fn size(bytes: u64) -> String {
    let (shift, unit) = match bytes {
        0..1024 => return format!("{bytes} B"),
        1024..1_048_576 => (10, "KiB"),
        1_048_576..1_073_741_824 => (20, "MiB"),
        1_073_741_824..1_099_511_627_776 => (30, "GiB"),
        _ => (40, "TiB"),
    };
    format!("{:.1} {unit}", bytes as f64 / (1_u64 << shift) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_preserves_exact_bytes_and_long_utf8_without_exposing_history() {
        let path = "д".repeat(600);
        let data = br#"{"version":{"major":2,"minor":5},"original_filesystem_size":1234567,
        "time_resolution":0.001,"history":[{"arguments":["private"]}]}"#;
        let output = summary(Path::new(&path), data, DetailSection::Overview).unwrap();
        assert!(output.contains(&path));
        assert!(output.contains("1.2 MiB (1234567 B)"));
        assert!(output.contains("0.001"));
        assert!(!output.contains("private"));
        assert_eq!(compressed(0, Some(0)), "0 B");
        assert_eq!(compressed(512, Some(1024)), "512 B  (50.00%)");
    }

    #[test]
    fn large_json_retains_numbers_and_original_whitespace_without_pretty_expansion() {
        let input = format!(
            r#"{{ "path":"{}", "ratio":0.1234567890123456789 }}"#,
            "x".repeat(262144)
        );
        assert_eq!(json_text(input.as_bytes().to_vec()).unwrap(), input);
        assert!(json_text(vec![b'!'; 262145]).is_err());
    }

    #[test]
    fn history_preserves_nested_values_and_cannot_inject_rows() {
        let data =
            serde_json::json!({"history":[{"arguments":["a\tb\nc"],"new_field":{"nested":123}}]});
        let output = history(&data);
        assert_eq!(output.lines().count(), 2);
        assert!(output.contains(r#""a\tb\nc""#));
        assert!(output.contains(r#"{"nested":123}"#));
    }

    #[test]
    fn history_separates_build_fields_and_preserves_argument_boundaries() {
        let data = serde_json::json!({"history":[{"arguments":["mkdwarfs","-i","a b"],
            "library_versions":[["zstd-1","lz4-2"]],"libdwarfs_version":{"git_desc":"v1"},
            "timestamp":{"epoch":123,"local":"1970-01-01T00:02:03"}}]});
        let output = history(&data);
        for expected in [
            "Tool\tmkdwarfs",
            "Argument 2\ta b",
            "Libraries\tzstd-1, lz4-2",
            "DwarFS git_desc\tv1",
            "Timestamp (UTC)\t1970-01-01T00:02:03",
            "timestamp.epoch\t123",
        ] {
            assert!(output.contains(expected), "{output}");
        }
    }

    #[test]
    fn text_only_offsets_and_memory_breakdown_survive_unknown_formats() {
        let rows = text_rows(
            "SECTION [V2.5] num=0, type=BLOCK, offset=64\n  metadata_root...253 bytes  5.0%\nfuture field",
        );
        assert!(rows.contains("offset=64"));
        assert!(rows.contains("metadata_root\t253 B  5.0%"));
        assert!(rows.contains("future field"));
        assert_eq!(text_rows("概要　123 bytes  5%"), "概要\t123 B  5%");
    }
}
