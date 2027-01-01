use super::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sniffed {
    pub kind: Kind,
    pub mime: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SniffError {
    Executable,
    Unknown,
    Mismatch {
        claimed: &'static str,
        found: &'static str,
    },
}

const REFUSED_EXT: &[&str] = &[
    "app",
    "exe",
    "msi",
    "dmg",
    "pkg",
    "mpkg",
    "iso",
    "dll",
    "dylib",
    "so",
    "bin",
    "run",
    "apk",
    "ipa",
    "deb",
    "rpm",
    "sh",
    "bash",
    "zsh",
    "fish",
    "command",
    "tool",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "scpt",
    "applescript",
    "js",
    "mjs",
    "jar",
    "py",
    "rb",
    "pl",
    "php",
    "workflow",
    "terminal",
    "webloc",
    "inetloc",
    "fileloc",
    "lnk",
    "desktop",
    "scr",
    "com",
    "action",
    "docm",
    "dotm",
    "xlsm",
    "xltm",
    "xlam",
    "xlsb",
    "pptm",
    "potm",
    "ppam",
    "ppsm",
    "sldm",
];

fn macros(bytes: &[u8]) -> bool {
    let zip = bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06");
    let ole = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    let wide = |text: &str| -> Vec<u8> { text.bytes().flat_map(|b| [b, 0]).collect() };
    (zip && (has(b"vbaProject.bin") || has(b"macroEnabled")))
        || (ole && (has(&wide("_VBA_PROJECT")) || has(&wide("Macros")) || has(b"_VBA_PROJECT")))
}

const OFFICE_ZIP: &[(&str, &str)] = &[
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("pages", "application/vnd.apple.pages"),
    ("numbers", "application/vnd.apple.numbers"),
    ("key", "application/vnd.apple.keynote"),
];

const OFFICE_OLE: &[(&str, &str)] = &[
    ("doc", "application/msword"),
    ("xls", "application/vnd.ms-excel"),
    ("ppt", "application/vnd.ms-powerpoint"),
];

pub fn extension(name: Option<&str>) -> Option<String> {
    let name = name?.rsplit(['/', '\\']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub fn claimed_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" | "heif" => "image/heic",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "svg" => "text/plain",
        "html" | "htm" => "text/plain",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "tar" => "application/x-tar",
        _ => {
            return OFFICE_ZIP
                .iter()
                .chain(OFFICE_OLE)
                .find(|(e, _)| *e == ext)
                .map(|(_, m)| *m)
        }
    })
}

const PLAIN_EXTENSIONS: [&str; 21] = [
    "png", "jpg", "gif", "webp", "heic", "mp3", "m4a", "wav", "ogg", "mp4", "mov", "webm", "pdf",
    "txt", "md", "csv", "json", "zip", "gz", "7z", "tar",
];

pub fn extension_of(mime: &str) -> &'static str {
    let office = OFFICE_ZIP.iter().chain(OFFICE_OLE).map(|(ext, _)| *ext);
    let mut known = PLAIN_EXTENSIONS.into_iter().chain(office);
    known
        .find(|ext| claimed_mime(ext) == Some(mime))
        .unwrap_or("bin")
}

fn ftyp(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        Some(&bytes[8..12])
    } else {
        None
    }
}

fn executable(bytes: &[u8]) -> bool {
    let head = |m: &[u8]| bytes.starts_with(m);
    head(&[0xFE, 0xED, 0xFA, 0xCE])
        || head(&[0xFE, 0xED, 0xFA, 0xCF])
        || head(&[0xCE, 0xFA, 0xED, 0xFE])
        || head(&[0xCF, 0xFA, 0xED, 0xFE])
        || head(&[0xCA, 0xFE, 0xBA, 0xBE])
        || head(b"\x7FELF")
        || head(b"MZ")
        || head(b"#!")
        || head(b"xar!")
        || head(b"dex\n")
        || (bytes.len() >= 512 && &bytes[bytes.len() - 512..bytes.len() - 508] == b"koly")
}

fn binary(bytes: &[u8]) -> Option<Sniffed> {
    let s = |kind, mime| Some(Sniffed { kind, mime });
    let head = |m: &[u8]| bytes.starts_with(m);
    if head(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return s(Kind::Image, "image/png");
    }
    if head(&[0xFF, 0xD8, 0xFF]) {
        return s(Kind::Image, "image/jpeg");
    }
    if head(b"GIF87a") || head(b"GIF89a") {
        return s(Kind::Image, "image/gif");
    }
    if bytes.len() >= 12 && head(b"RIFF") {
        return match &bytes[8..12] {
            b"WEBP" => s(Kind::Image, "image/webp"),
            b"WAVE" => s(Kind::Audio, "audio/wav"),
            _ => None,
        };
    }
    if let Some(brand) = ftyp(bytes) {
        return match brand {
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1" => {
                s(Kind::Image, "image/heic")
            }
            b"M4A " | b"M4B " => s(Kind::Audio, "audio/mp4"),
            b"qt  " => s(Kind::Video, "video/quicktime"),
            b"isom" | b"iso2" | b"iso4" | b"iso5" | b"iso6" | b"mp41" | b"mp42" | b"avc1"
            | b"M4V " | b"M4VP" | b"dash" | b"3gp4" | b"3gp5" | b"3g2a" => {
                s(Kind::Video, "video/mp4")
            }
            _ => None,
        };
    }
    if head(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return s(Kind::Video, "video/webm");
    }
    if head(b"OggS") {
        return s(Kind::Audio, "audio/ogg");
    }
    if head(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0 && bytes[1] != 0xFF)
    {
        return s(Kind::Audio, "audio/mpeg");
    }
    if head(b"%PDF-") {
        return s(Kind::File, "application/pdf");
    }
    if head(b"PK\x03\x04") || head(b"PK\x05\x06") {
        return s(Kind::File, "application/zip");
    }
    if head(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return s(Kind::File, "application/x-ole-storage");
    }
    if head(&[0x1F, 0x8B]) {
        return s(Kind::File, "application/gzip");
    }
    if head(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
        return s(Kind::File, "application/x-7z-compressed");
    }
    if bytes.len() > 262 && &bytes[257..262] == b"ustar" {
        return s(Kind::File, "application/x-tar");
    }
    None
}

fn text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn same(claimed: &str, found: &str) -> bool {
    claimed == found
        || matches!(
            (claimed, found),
            ("video/mp4", "video/quicktime")
                | ("video/quicktime", "video/mp4")
                | ("audio/mp4", "video/mp4")
        )
        || (claimed == "text/plain" && (found.starts_with("text/") || found == "application/json"))
}

pub fn sniff(bytes: &[u8], name: Option<&str>, mime: Option<&str>) -> Result<Sniffed, SniffError> {
    let ext = extension(name);
    if ext.as_deref().is_some_and(|e| REFUSED_EXT.contains(&e))
        || executable(bytes)
        || macros(bytes)
    {
        return Err(SniffError::Executable);
    }
    let by_name = ext.as_deref().and_then(claimed_mime);
    let by_mime = mime.and_then(|m| {
        let m = m
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        [
            "image/png",
            "image/jpeg",
            "image/gif",
            "image/webp",
            "image/heic",
            "audio/mpeg",
            "audio/mp4",
            "audio/wav",
            "audio/ogg",
            "video/mp4",
            "video/quicktime",
            "video/webm",
            "application/pdf",
            "text/plain",
            "text/markdown",
            "text/csv",
            "application/json",
        ]
        .into_iter()
        .find(|k| *k == m)
    });
    let found = match binary(bytes) {
        Some(found) => refine(found, ext.as_deref()),
        None if text(bytes) => match (text_type(bytes, ext.as_deref()), by_name) {
            (Err(SniffError::Unknown), Some(claimed)) => {
                return Err(SniffError::Mismatch {
                    claimed,
                    found: "text/plain",
                })
            }
            (other, _) => other?,
        },
        None => return Err(SniffError::Unknown),
    };
    for claimed in [by_name, by_mime].into_iter().flatten() {
        if !same(claimed, found.mime) {
            return Err(SniffError::Mismatch {
                claimed,
                found: found.mime,
            });
        }
    }
    if found.mime == "video/mp4" && by_name.or(by_mime) == Some("audio/mp4") {
        return Ok(Sniffed {
            kind: Kind::Audio,
            mime: "audio/mp4",
        });
    }
    Ok(found)
}

fn refine(found: Sniffed, ext: Option<&str>) -> Sniffed {
    let table = match found.mime {
        "application/zip" => OFFICE_ZIP,
        "application/x-ole-storage" => OFFICE_OLE,
        _ => return found,
    };
    match ext.and_then(|e| table.iter().find(|(x, _)| *x == e)) {
        Some((_, mime)) => Sniffed {
            kind: Kind::File,
            mime,
        },
        None if found.mime == "application/x-ole-storage" => Sniffed {
            kind: Kind::File,
            mime: "application/octet-stream",
        },
        None => found,
    }
}

fn text_type(bytes: &[u8], ext: Option<&str>) -> Result<Sniffed, SniffError> {
    let mime = match ext {
        Some("md" | "markdown") => "text/markdown",
        Some("csv") => "text/csv",
        Some("svg") => "text/plain",
        Some("html" | "htm") => "text/plain",
        Some("json") => {
            if serde_json::from_slice::<serde_json::Value>(bytes).is_err() {
                return Err(SniffError::Mismatch {
                    claimed: "application/json",
                    found: "text/plain",
                });
            }
            "application/json"
        }
        Some("txt" | "log") | None => "text/plain",
        Some(_) => return Err(SniffError::Unknown),
    };
    Ok(Sniffed {
        kind: Kind::File,
        mime,
    })
}
