use super::sniff_tests::{jpeg, png};
use super::thumbs::{decode, wav_duration, CodePreviewer, Previewer};
use super::Kind;

#[test]
fn an_image_gets_small_and_large_webp_thumbnails() {
    let p = CodePreviewer.preview(Kind::Image, "image/png", &png(1600, 800));
    assert!(!p.unsupported);
    assert_eq!((p.width, p.height), (Some(1600), Some(800)));
    let sizes: Vec<u32> = p.thumbs.iter().map(|(s, _)| *s).collect();
    assert_eq!(sizes, vec![256, 1024]);
    let small = image::load_from_memory(&p.thumbs[0].1).unwrap();
    assert_eq!((small.width(), small.height()), (256, 128));
}

#[test]
fn a_small_image_gets_one_thumbnail() {
    let p = CodePreviewer.preview(Kind::Image, "image/jpeg", &jpeg(100, 50));
    assert_eq!(p.thumbs.len(), 1);
    assert_eq!(p.thumbs[0].0, 256);
}

#[test]
fn location_metadata_is_dropped_from_thumbnails() {
    let mut bytes = jpeg(64, 64);
    let exif = b"Exif\0\0MM\0*GPSLatitude=10.77";
    let mut app1 = vec![0xFF, 0xE1];
    app1.extend(((exif.len() + 2) as u16).to_be_bytes());
    app1.extend_from_slice(exif);
    bytes.splice(2..2, app1);
    let p = CodePreviewer.preview(Kind::Image, "image/jpeg", &bytes);
    assert!(!p.thumbs.is_empty());
    for (_, t) in &p.thumbs {
        assert!(!t.windows(4).any(|w| w == b"Exif"));
        assert!(!t.windows(3).any(|w| w == b"GPS"));
    }
}

#[test]
fn a_huge_image_is_not_decoded() {
    let mut bytes = png(1, 1);
    bytes[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&100_000u32.to_be_bytes());
    assert!(decode(&bytes, "image/png").is_none());
    let p = CodePreviewer.preview(Kind::Image, "image/png", &bytes);
    assert!(p.unsupported);
    assert!(p.thumbs.is_empty());
}

#[test]
fn other_kinds_show_an_icon() {
    for (kind, mime) in [
        (Kind::Video, "video/mp4"),
        (Kind::File, "application/pdf"),
        (Kind::Image, "image/heic"),
    ] {
        let p = CodePreviewer.preview(kind, mime, b"whatever");
        assert!(p.unsupported);
        assert!(p.thumbs.is_empty());
    }
}

#[test]
fn the_child_answer_round_trips_and_a_bad_one_is_refused() {
    let bytes = png(600, 300);
    let out = super::thumbs::serve("image", "image/png", &mut bytes.as_slice());
    let p = super::thumbs::decode_preview(&out).unwrap();
    assert_eq!((p.width, p.height), (Some(600), Some(300)));
    assert_eq!(
        p.thumbs.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
        vec![256, 1024]
    );
    let bad = br#"{"thumbs":[{"size":256,"data":"PHN2Zz4="}],"unsupported":false}"#;
    assert!(super::thumbs::decode_preview(bad).is_none());
    let odd = br#"{"thumbs":[{"size":9999,"data":"UklGRg=="}]}"#;
    assert!(super::thumbs::decode_preview(odd).is_none());
    let icon = super::thumbs::serve("program", "x", &mut b"MZ".as_slice());
    assert!(super::thumbs::decode_preview(&icon).unwrap().unsupported);
}

#[test]
fn a_wav_has_a_duration() {
    let rate: u32 = 8_000;
    let mut w = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(rate.to_le_bytes());
    w.extend(rate.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(8u16.to_le_bytes());
    w.extend(b"data");
    w.extend((rate * 2).to_le_bytes());
    w.extend(vec![128u8; (rate * 2) as usize]);
    assert_eq!(wav_duration(&w), Some(2_000));
    let p = CodePreviewer.preview(Kind::Audio, "audio/wav", &w);
    assert_eq!(p.duration_ms, Some(2_000));
}
