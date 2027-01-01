//! Shows vault files inside the app without ever writing them to the disk.

use crate::vault::{Contents, Entry};
use tauri::http::{header, Response, StatusCode};

const MAX_TEXT: u64 = 5 * 1024 * 1024;
const MAX_WHOLE: u64 = 300 * 1024 * 1024;
/// Videos are asked for in parts. This is the most given at a time.
const MAX_PART: u64 = 4 * 1024 * 1024;

/// How to show a file, and its type for the browser, going by its ending.
/// Web pages are shown as plain text, so nothing inside them can run.
pub fn kind(name: &str) -> Option<(&'static str, &'static str)> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ending.as_str() {
        "jpg" | "jpeg" | "jfif" => ("image", "image/jpeg"),
        "png" => ("image", "image/png"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        "avif" => ("image", "image/avif"),
        "bmp" => ("image", "image/bmp"),
        "ico" => ("image", "image/x-icon"),
        "svg" => ("image", "image/svg+xml"),
        "mp4" | "m4v" | "mov" => ("video", "video/mp4"),
        "webm" => ("video", "video/webm"),
        "mkv" => ("video", "video/x-matroska"),
        "mp3" => ("audio", "audio/mpeg"),
        "wav" => ("audio", "audio/wav"),
        "m4a" => ("audio", "audio/mp4"),
        "aac" => ("audio", "audio/aac"),
        "flac" => ("audio", "audio/flac"),
        "ogg" | "opus" => ("audio", "audio/ogg"),
        "pdf" => ("pdf", "application/pdf"),
        "txt" | "md" | "csv" | "tsv" | "log" | "json" | "xml" | "html" | "htm" | "css" | "js"
        | "ts" | "py" | "rs" | "c" | "h" | "cpp" | "cs" | "java" | "ini" | "cfg" | "yaml"
        | "yml" | "toml" | "bat" | "ps1" | "sh" | "sql" | "srt" | "tex" => ("text", "text/plain"),
        _ => return None,
    })
}

pub fn text(entry: &Entry, mut contents: Contents) -> Result<Vec<u8>, String> {
    if entry.size > MAX_TEXT {
        return Err("This text is too big to show here. Take it out to read it.".into());
    }
    contents
        .read_part(0, entry.size as usize)
        .map_err(|_| "This vault file is damaged.".into())
}

/// Understands "bytes=5-9", "bytes=5-" and "bytes=-5". Gives the first byte and
/// the number of bytes, or none if the file has no such part.
fn parse_range(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (size.saturating_sub(last.parse().ok()?), size.checked_sub(1)?),
        (from, "") => (from.parse().ok()?, size.checked_sub(1)?),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.min(size.checked_sub(1)?)),
    };
    (from <= to).then(|| (from, (to - from + 1).min(MAX_PART)))
}

pub fn respond(file: Result<(Entry, Contents), String>, range: Option<&str>) -> Response<Vec<u8>> {
    let answer = |status| {
        Response::builder()
            .status(status)
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
    };
    let refuse = |status| answer(status).body(vec![]).unwrap();

    let Ok((entry, mut contents)) = file else {
        return refuse(StatusCode::NOT_FOUND);
    };
    let Some((_, mime)) = kind(&entry.name).filter(|k| k.0 != "text") else {
        return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    };
    let (status, from, len) = match range.map(|r| parse_range(r, entry.size)) {
        Some(Some((from, len))) => (StatusCode::PARTIAL_CONTENT, from, len),
        Some(None) => return refuse(StatusCode::RANGE_NOT_SATISFIABLE),
        None if entry.size > MAX_WHOLE => return refuse(StatusCode::PAYLOAD_TOO_LARGE),
        None => (StatusCode::OK, 0, entry.size),
    };
    let Ok(body) = contents.read_part(from, len as usize) else {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let mut response = answer(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len);
    if status == StatusCode::PARTIAL_CONTENT {
        let part = format!("bytes {from}-{}/{}", from + len - 1, entry.size);
        response = response.header(header::CONTENT_RANGE, part);
    }
    response.body(body).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=5-9", 100), Some((5, 5)));
        assert_eq!(parse_range("bytes=5-", 100), Some((5, 95)));
        assert_eq!(parse_range("bytes=-5", 100), Some((95, 5)));
        assert_eq!(parse_range("bytes=-500", 100), Some((0, 100)));
        assert_eq!(parse_range("bytes=90-500", 100), Some((90, 10)));
        assert_eq!(parse_range("bytes=0-", MAX_PART * 2), Some((0, MAX_PART)));
        for bad in ["bytes=100-", "bytes=9-5", "bytes=-0", "bytes=a-b", "lines=1-2", "bytes=0-1,5-6"] {
            assert_eq!(parse_range(bad, 100), None, "{bad}");
        }
        assert_eq!(parse_range("bytes=0-", 0), None);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("A.JPG").unwrap().0, "image");
        assert_eq!(kind("page.html").unwrap(), ("text", "text/plain"));
        assert!(kind("setup.exe").is_none() && kind("jpg").is_none());
    }
}
