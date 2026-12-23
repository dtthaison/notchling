use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

use super::image_fit::{decode, raster, FileStamp, Fit, Room};

fn png(picture: RgbaImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture)
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("a png");
    bytes.into_inner()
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
