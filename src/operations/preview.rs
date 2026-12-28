//! Read a single regular file through a bounded archive pipe. Never unpack paths.
use super::{Key, Result, Tools, extract, integrity, message, process};
use image::{ImageFormat, ImageReader, Limits};
use std::{
    io::{Cursor, Read, Write},
    ops::ControlFlow,
    path::Path,
    sync::atomic::AtomicBool,
};

pub(crate) const MAX_FILE: u64 = 8 * 1024 * 1024;
pub(super) const MAX_TEXT: usize = 256 * 1024;

pub enum FilePreview {
    Text(String),
    Image(image::RgbaImage),
}

fn unsupported() -> String {
    message(Key::FileUnsupported).to_owned()
}

pub(crate) fn read_file(
    tools: &Tools,
    image: &Path,
    path: &str,
    pattern: &str,
    size: u64,
    stop: &AtomicBool,
) -> Result<FilePreview> {
    decode(read_bytes(tools, image, path, pattern, size, None, stop)?)
}

pub(crate) fn export_file(
    tools: &Tools,
    image: &Path,
    path: &str,
    pattern: &str,
    size: u64,
    output: &Path,
    stop: &AtomicBool,
) -> Result<super::Report> {
    let mut log = String::new();
    let mut report = super::inspect::save_report(output, stop, |file| {
        let bytes = read_bytes(tools, image, path, pattern, size, Some(&mut log), stop)?;
        file.write_all(&bytes).map_err(|e| e.to_string())
    })?;
    log.push_str(&super::with_path(super::PathKey::Extracted, output));
    report.output = log;
    Ok(report)
}

fn read_bytes(
    tools: &Tools,
    image: &Path,
    path: &str,
    pattern: &str,
    size: u64,
    export_log: Option<&mut String>,
    stop: &AtomicBool,
) -> Result<Vec<u8>> {
    if size > MAX_FILE {
        return Err(unsupported());
    }
    let (mut cmd, stamp) = extract::pinned_command(tools, image, None)?;
    if let Some(log) = export_log {
        let integrity::Access::Allow(check) =
            integrity::before_extract(tools, image, stamp, stop, &mut |_| {})?
        else {
            return Err(message(Key::RecoveryManual).into());
        };
        if let Some(text) = check {
            log.push_str(&text);
            log.push('\n');
        }
    }
    cmd.args([
        "--input",
        "/input.dwarfs",
        // GNU tar expands sparse extents. PAX uses a synthetic name and a sparse map.
        "--format=gnutar",
        "--skip-devices",
        "--skip-specials",
    ])
    .arg(format!("--pattern={pattern}"));
    tools.options.read(&mut cmd)?;
    let mut data = Vec::new();
    if process::stream_report(cmd, stop, |chunk| {
        // Allow directory headers and long-name records for nested paths.
        if data.len() + chunk.len() > size as usize + 1024 * 1024 {
            return Ok(ControlFlow::Break(()));
        }
        data.extend_from_slice(chunk);
        Ok(ControlFlow::Continue(()))
    })?
    .is_break()
    {
        return Err(unsupported());
    }
    let mut archive = tar::Archive::new(data.as_slice());
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.header().entry_type().is_file()
            && entry.path_bytes().as_ref() == path.as_bytes()
            && entry.size() == size
        {
            let mut bytes = Vec::new();
            entry
                .take(size + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 == size {
                stamp.verify(image)?;
                return Ok(bytes);
            }
        }
    }
    Err(unsupported())
}

fn decode(bytes: Vec<u8>) -> Result<FilePreview> {
    if let Ok(
        format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP),
    ) = image::guess_format(&bytes)
    {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(96 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| unsupported())?;
        return Ok(FilePreview::Image(image.into_rgba8()));
    }
    if bytes.len() > MAX_TEXT || bytes.contains(&0) {
        return Err(unsupported());
    }
    String::from_utf8(bytes)
        .map(FilePreview::Text)
        .map_err(|_| unsupported())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_binary_and_unbounded_content() {
        assert!(decode(vec![0]).is_err());
        assert!(decode(vec![255]).is_err());
        assert!(decode(vec![b'x'; MAX_TEXT + 1]).is_err());
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(4097, 1)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        assert!(decode(bytes.into_inner()).is_err());
    }
}
