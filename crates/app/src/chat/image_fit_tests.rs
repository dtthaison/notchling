use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

use super::image_fit::{
    decode, dimensions, raster, read, vector, FileStamp, Fit, Looks, Room, MAX_FILE,
};

fn encoded(picture: RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture)
        .write_to(&mut bytes, format)
        .expect("a picture");
    bytes.into_inner()
}

fn png(picture: RgbaImage) -> Vec<u8> {
    encoded(picture, ImageFormat::Png)
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nl-image-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn a_file_is_looked_at_once_a_second_and_its_shape_follows_it() {
    let folder = scratch("looks");
    let path = folder.join("shot.png");
    std::fs::write(&path, png(RgbaImage::new(2, 1))).expect("written");
    let mut looks = Looks::default();
    let start = Instant::now();
    assert_eq!(looks.shape(&path, start), Some((2, 1)));
    let (first, cached_until) = looks.stamp(&path, start);
    assert_eq!(cached_until, None, "just looked");
    std::fs::write(&path, png(RgbaImage::new(1, 9))).expect("written");
    let soon = start + Duration::from_millis(900);
    let until = Some(start + Duration::from_secs(1));
    assert_eq!(looks.stamp(&path, soon), (first.clone(), until));
    assert_eq!(looks.shape(&path, soon), Some((2, 1)));
    let later = start + Duration::from_secs(1);
    assert_ne!(looks.stamp(&path, later).0, first);
    assert_eq!(looks.shape(&path, later), Some((1, 9)));
    std::fs::remove_dir_all(&folder).ok();
}

fn svg(width: &str, height: &str) -> Vec<u8> {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>\
         <rect width='100%' height='100%' fill='#ff0000'/></svg>"
    )
    .into_bytes()
}

fn wide() -> Room {
    Room::new(20_000.0, 20_000.0, 2.0, Fit::Contain)
}

#[test]
fn an_svg_is_drawn_at_twice_its_size_in_the_order_the_screen_takes() {
    let shown = vector(&svg("12", "8"), wide()).expect("drawn");
    assert_eq!(shown.dimensions(), (24, 16));
    assert_eq!(shown.get_pixel(0, 0).0, [0, 0, 255, 255]);
}

#[test]
fn a_big_svg_is_drawn_only_as_big_as_its_room() {
    let room = Room::new(100.0, 100.0, 2.0, Fit::Contain);
    let shown = vector(&svg("6000", "3000"), room).expect("drawn");
    assert_eq!(shown.dimensions(), (200, 100));
    assert_eq!(shown.get_pixel(199, 99).0, [0, 0, 255, 255]);
}

#[test]
fn an_svg_too_big_to_draw_is_refused_however_its_size_is_written() {
    for (width, height) in [("6000", "6000"), ("2000mm", "2000mm"), ("41000", "8")] {
        assert_eq!(
            vector(&svg(width, height), wide()).err().as_deref(),
            Some("the picture is too big"),
            "{width} by {height}"
        );
    }
}

fn holding(link: &str) -> Vec<u8> {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'>\
         <image width='4' height='4' href='{link}'/></svg>"
    )
    .into_bytes()
}

fn inline(mime: &str, bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|byte| format!("%{byte:02X}")).collect();
    format!("data:{mime},{text}")
}

fn corner(svg: &[u8]) -> [u8; 4] {
    vector(svg, wide()).expect("drawn").get_pixel(4, 4).0
}

#[test]
fn an_svg_reads_no_other_file_and_shows_only_what_it_holds() {
    let folder = scratch("linked");
    let other = folder.join("other.svg");
    std::fs::write(&other, svg("4", "4")).expect("written");
    let nothing = [0, 0, 0, 0];
    assert_eq!(corner(&holding(&other.to_string_lossy())), nothing);
    assert_eq!(
        corner(&holding(&format!("file://{}", other.display()))),
        nothing
    );
    let held = inline("image/svg+xml", &svg("4", "4"));
    assert_eq!(corner(&holding(&held)), [0, 0, 255, 255]);
    std::fs::remove_dir_all(&folder).ok();
}

const PACKED: [u8; 100] = [
    0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x6d, 0x8c, 0xbb, 0x0e, 0x80, 0x20,
    0x0c, 0x00, 0x7f, 0xa5, 0x5b, 0x37, 0x4b, 0xd4, 0xc9, 0x00, 0x3f, 0x23, 0x48, 0x49, 0xf0, 0x11,
    0x68, 0xac, 0x9f, 0xaf, 0xec, 0x6e, 0x97, 0xdc, 0xe5, 0x6c, 0xbb, 0x13, 0x3c, 0x7b, 0x39, 0x9a,
    0x43, 0x16, 0xb9, 0x16, 0x22, 0x55, 0x1d, 0x74, 0x1a, 0xce, 0x9a, 0x68, 0x34, 0xc6, 0xd0, 0x57,
    0x20, 0x68, 0x0e, 0xc2, 0x0e, 0x67, 0x04, 0x8e, 0x39, 0xb1, 0x74, 0xf4, 0xb6, 0xc6, 0x55, 0x7e,
    0x15, 0x6c, 0xb9, 0x14, 0x87, 0x35, 0x06, 0x24, 0x6f, 0xfb, 0xc2, 0xbf, 0x28, 0x76, 0xb5, 0x4d,
    0x6a, 0x00, 0x00, 0x00,
];

#[test]
fn a_packed_svg_is_refused_alone_and_inside_another() {
    assert_eq!(
        vector(&PACKED, wide()).err().as_deref(),
        Some("not a picture")
    );
    let held = inline("image/svg+xml", &PACKED);
    assert_eq!(corner(&holding(&held)), [0, 0, 0, 0]);
}

#[test]
fn a_file_past_the_size_cap_is_not_read() {
    let folder = scratch("big");
    let path = folder.join("big.png");
    let file = std::fs::File::create(&path).expect("a file");
    file.set_len(MAX_FILE).expect("sized");
    assert_eq!(read(&path).map(|b| b.len() as u64), Ok(MAX_FILE));
    file.set_len(MAX_FILE + 1).expect("sized");
    assert!(read(&path).is_err());
    assert!(read(&folder).is_err(), "a folder is no picture");
    std::fs::remove_dir_all(&folder).ok();
}

#[cfg(unix)]
#[test]
fn a_pipe_named_like_a_picture_cannot_hold_a_thread() {
    use std::os::unix::ffi::OsStrExt;
    let folder = scratch("pipe");
    let path = folder.join("pipe.png");
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("a name");
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let (sent, got) = std::sync::mpsc::channel();
    let pipe = path.clone();
    std::thread::spawn(move || sent.send(read(&pipe).is_err()));
    assert_eq!(got.recv_timeout(Duration::from_secs(5)), Ok(true));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_header_past_the_limits_is_not_decoded() {
    let bytes = png(RgbaImage::new(40_001, 1));
    let room = Room::new(16.0, 16.0, 1.0, Fit::Cover);
    assert!(decode(&bytes, ImageFormat::Png, room).is_err());
    let bytes = png(RgbaImage::new(40_000, 1));
    assert!(decode(&bytes, ImageFormat::Png, room).is_ok());
}

#[test]
fn bmp_tiff_and_svg_say_their_real_size() {
    for format in [ImageFormat::Bmp, ImageFormat::Tiff] {
        let bytes = encoded(RgbaImage::new(31, 17), format);
        assert_eq!(dimensions(&bytes), Some((31, 17)), "{format:?}");
    }
    assert_eq!(
        dimensions(br#"<svg width="64" height="20"/>"#),
        Some((64, 20))
    );
    assert_eq!(dimensions(b"hello"), None);
}

#[test]
fn the_room_is_in_device_pixels() {
    let room = Room::new(318.0, 118.0, 2.0, Fit::Cover);
    assert_eq!((room.width, room.height), (636, 236));
    let room = Room::new(318.0, 118.0, 1.0, Fit::Cover);
    assert_eq!((room.width, room.height), (318, 118));
    let room = Room::new(100.2, 0.0, 2.0, Fit::Contain);
    assert_eq!((room.width, room.height), (201, 1));
}

#[test]
fn cover_covers_the_box_and_contain_stays_inside_it() {
    let cover = Room::new(100.0, 100.0, 2.0, Fit::Cover);
    assert_eq!(cover.target((3024, 1964)), (308, 200));
    assert_eq!(cover.target((1964, 3024)), (200, 308));
    let contain = Room::new(100.0, 100.0, 2.0, Fit::Contain);
    assert_eq!(contain.target((3024, 1964)), (200, 130));
    assert_eq!(contain.target((1964, 3024)), (130, 200));
    assert_eq!(cover.target((400, 400)), (200, 200));
}

#[test]
fn a_picture_is_never_upscaled() {
    let room = Room::new(360.0, 240.0, 2.0, Fit::Cover);
    assert_eq!(room.target((64, 48)), (64, 48));
    assert_eq!(room.target((2000, 100)), (2000, 100));
    let room = Room::new(360.0, 240.0, 2.0, Fit::Contain);
    assert_eq!(room.target((720, 480)), (720, 480));
}

#[test]
fn an_odd_shape_keeps_its_pixels_rather_than_lose_its_shape() {
    for fit in [Fit::Cover, Fit::Contain] {
        let room = Room::new(320.0, 120.0, 2.0, fit);
        assert_eq!(room.target((1, 5000)), (1, 5000));
        assert_eq!(room.target((5000, 1)), (5000, 1));
        assert_eq!(room.target((0, 0)), (0, 0));
    }
    let contain = Room::new(100.0, 100.0, 2.0, Fit::Contain);
    assert_eq!(contain.target((100, 50_000)), (100, 50_000));
}

#[test]
fn a_retina_screenshot_is_decoded_at_the_size_it_is_shown() {
    let bytes = png(RgbaImage::from_pixel(3024, 1964, Rgba([200, 100, 50, 255])));
    let format = raster(&bytes).expect("a png");
    let room = Room::new(318.0, 118.0, 2.0, Fit::Cover);
    let shown = decode(&bytes, format, room).expect("decoded");
    assert_eq!(shown.dimensions(), (636, 414));
    assert_eq!(shown.as_raw().len(), 636 * 414 * 4);
    assert_eq!(shown.get_pixel(10, 10).0, [50, 100, 200, 255]);
}

#[test]
fn clear_pixels_leave_no_dark_edge() {
    let half = RgbaImage::from_fn(64, 64, |x, _| {
        if x % 2 == 0 {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    let bytes = png(half);
    let room = Room::new(16.0, 16.0, 1.0, Fit::Cover);
    let shown = decode(&bytes, ImageFormat::Png, room).expect("decoded");
    let middle = shown.get_pixel(8, 8).0;
    assert!(
        middle[0] > 250 && middle[3] > 100 && middle[3] < 160,
        "{middle:?}"
    );
}

#[test]
fn bytes_that_are_no_picture_say_so() {
    assert_eq!(raster(b"<svg/>"), None);
    let room = Room::new(16.0, 16.0, 1.0, Fit::Cover);
    assert!(decode(b"\x89PNG\r\n\x1a\ncut", ImageFormat::Png, room).is_err());
}

#[test]
fn a_changed_file_gets_a_new_key() {
    let folder = std::env::temp_dir().join(format!("nl-image-fit-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("shot.png");
    let gone = FileStamp::of(&path);
    assert_eq!((gone.modified, gone.len), (0, 0));
    std::fs::write(&path, b"one").expect("written");
    let first = FileStamp::of(&path);
    assert_eq!(first, FileStamp::of(&path));
    std::fs::write(&path, b"another").expect("written");
    let second = FileStamp::of(&path);
    assert_ne!(first, second);
    assert_eq!(second.path, path);
    std::fs::remove_dir_all(&folder).ok();
}

fn drawing(inside: &str) -> Vec<u8> {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='1000' height='1000'>{inside}</svg>")
        .into_bytes()
}

#[test]
fn an_svg_nested_without_end_is_refused_before_it_is_parsed() {
    let deep = |levels: usize| {
        drawing(&format!(
            "{}<rect width='9' height='9'/>{}",
            "<g>".repeat(levels),
            "</g>".repeat(levels)
        ))
    };
    assert!(vector(&deep(150), wide()).is_ok());
    assert_eq!(
        vector(&deep(200_000), wide()).err().as_deref(),
        Some("the picture is too deep")
    );
    let held = inline("image/svg+xml", &deep(2_000));
    assert_eq!(corner(&holding(&held)), [0, 0, 0, 0]);
    let flat = "<!-- <g> --><g/><?a <g>?><g><![CDATA[<g>]]></g>".repeat(300);
    assert!(vector(&drawing(&flat), wide()).is_ok());
}

#[test]
fn an_svg_whose_layers_need_too_much_memory_is_refused() {
    let layered = |levels: usize, size: usize| {
        drawing(&format!(
            "{}<rect width='{size}' height='{size}'/>{}",
            "<g opacity='.5'>".repeat(levels),
            "</g>".repeat(levels)
        ))
    };
    assert!(vector(&layered(10, 1000), wide()).is_ok());
    for (levels, size) in [(60, 1000), (10, 90_000)] {
        assert_eq!(
            vector(&layered(levels, size), wide()).err().as_deref(),
            Some("the picture is too big"),
            "{levels} layers of {size}"
        );
    }
}

#[test]
fn text_in_an_svg_finds_its_fonts() {
    let text = "<text x='0' y='800' font-family='Helvetica' font-size='900'>M</text>";
    let shown = vector(&drawing(text), wide()).expect("drawn");
    assert!(shown.pixels().any(|pixel| pixel.0[3] == u8::MAX));
}
