use super::sniff::{sniff, SniffError};
use super::Kind;

pub fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([20, 120, 200]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

#[test]
fn types_come_from_the_bytes() {
    let found = sniff(&png(4, 4), Some("a.png"), None).unwrap();
    assert_eq!((found.kind, found.mime), (Kind::Image, "image/png"));
    let found = sniff(&jpeg(4, 4), None, None).unwrap();
    assert_eq!(found.mime, "image/jpeg");
    let found = sniff(b"%PDF-1.7\n...", Some("r.pdf"), None).unwrap();
    assert_eq!((found.kind, found.mime), (Kind::File, "application/pdf"));
    let found = sniff(b"ID3\x04\0\0\0\0\0\0", Some("song.mp3"), None).unwrap();
    assert_eq!(found.kind, Kind::Audio);
    let mut mov = vec![0, 0, 0, 20];
    mov.extend_from_slice(b"ftypqt  \0\0\0\0");
    assert_eq!(
        sniff(&mov, Some("clip.mov"), None).unwrap().kind,
        Kind::Video
    );
    let mut m4a = vec![0, 0, 0, 20];
    m4a.extend_from_slice(b"ftypisom\0\0\0\0");
    let found = sniff(&m4a, Some("voice.m4a"), None).unwrap();
    assert_eq!((found.kind, found.mime), (Kind::Audio, "audio/mp4"));
    let found = sniff(b"# Notes\n\nhello", Some("n.md"), None).unwrap();
    assert_eq!(found.mime, "text/markdown");
}

#[test]
fn bytes_that_are_not_their_claimed_type_are_refused() {
    assert_eq!(
        sniff(&jpeg(2, 2), Some("photo.png"), None),
        Err(SniffError::Mismatch {
            claimed: "image/png",
            found: "image/jpeg"
        })
    );
    assert!(matches!(
        sniff(&png(2, 2), None, Some("image/jpeg")),
        Err(SniffError::Mismatch { .. })
    ));
    assert!(matches!(
        sniff(b"hello", Some("x.pdf"), None),
        Err(SniffError::Mismatch { .. })
    ));
    assert!(matches!(
        sniff(b"{not json", Some("x.json"), None),
        Err(SniffError::Mismatch { .. })
    ));
    assert_eq!(
        sniff(&[0u8, 1, 2, 3, 4, 5, 6, 7], Some("x.bin2"), None),
        Err(SniffError::Unknown)
    );
}

#[test]
fn programs_and_scripts_are_refused() {
    for bytes in [
        &b"\xCF\xFA\xED\xFE rest"[..],
        b"\x7FELF\x02\x01",
        b"MZ\x90\0",
        b"#!/bin/sh\necho hi\n",
        b"xar!\0\x1c",
    ] {
        assert_eq!(
            sniff(bytes, Some("cat.png"), None),
            Err(SniffError::Executable)
        );
    }
    for name in [
        "run.sh",
        "Setup.pkg",
        "Tool.app",
        "x.dmg",
        "a.command",
        "b.js",
    ] {
        assert_eq!(
            sniff(b"plain text", Some(name), None),
            Err(SniffError::Executable)
        );
    }
}

#[test]
fn svg_and_html_are_kept_as_plain_text_so_no_script_runs() {
    let found = sniff(
        b"<svg xmlns='http://www.w3.org/2000/svg'><script>x()</script></svg>",
        Some("a.svg"),
        None,
    )
    .unwrap();
    assert_eq!((found.kind, found.mime), (Kind::File, "text/plain"));
    let found = sniff(b"<html></html>", Some("a.html"), None).unwrap();
    assert_eq!((found.kind, found.mime), (Kind::File, "text/plain"));
}

#[test]
fn macro_enabled_office_files_are_refused_by_name_and_by_content() {
    let mut zip = b"PK\x03\x04".to_vec();
    zip.extend_from_slice(b"word/document.xml");
    for name in ["a.docm", "a.xlsm", "a.pptm", "a.xlsb"] {
        assert_eq!(
            sniff(&zip, Some(name), None),
            Err(SniffError::Executable),
            "{name}"
        );
    }
    let mut renamed = b"PK\x03\x04".to_vec();
    renamed.extend_from_slice(b"word/vbaProject.bin");
    assert_eq!(
        sniff(&renamed, Some("a.docx"), None),
        Err(SniffError::Executable)
    );
    assert_eq!(
        sniff(&renamed, Some("a.zip"), None),
        Err(SniffError::Executable)
    );
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.extend("_VBA_PROJECT".bytes().flat_map(|b| [b, 0]));
    assert_eq!(
        sniff(&ole, Some("a.doc"), None),
        Err(SniffError::Executable)
    );
    assert!(sniff(&zip, Some("a.docx"), None).is_ok());
}

#[test]
fn office_files_take_their_type_from_the_name_only_inside_the_right_container() {
    let found = sniff(b"PK\x03\x04rest", Some("plan.docx"), None).unwrap();
    assert!(found.mime.contains("wordprocessingml"));
    assert!(matches!(
        sniff(b"PK\x03\x04rest", Some("plan.doc"), None),
        Err(SniffError::Mismatch { .. })
    ));
}
