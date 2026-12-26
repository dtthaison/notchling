#![cfg(target_os = "macos")]

use gpui::{
    hsla, point, px, size, Bounds, Hsla, OffscreenItem, OffscreenRenderer, Path, PathBuilder,
    Pixels, Point,
};

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 800;

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn circle(builder: &mut PathBuilder, x: f32, y: f32, r: f32) {
    builder.move_to(at(x + r, y));
    builder.curve_to(at(x, y + r), at(x + r, y + r));
    builder.curve_to(at(x - r, y), at(x - r, y + r));
    builder.curve_to(at(x, y - r), at(x - r, y - r));
    builder.curve_to(at(x + r, y), at(x + r, y - r));
    builder.close();
}

fn built(builder: PathBuilder) -> Path<Pixels> {
    builder.build().expect("the path tessellates")
}

fn blob(x: f32, y: f32) -> Path<Pixels> {
    let mut builder = PathBuilder::fill();
    builder.move_to(at(x, y));
    builder.curve_to(at(x + 220.3, y + 40.7), at(x + 90.1, y - 85.5));
    builder.curve_to(at(x + 140.9, y + 190.2), at(x + 310.4, y + 150.6));
    builder.curve_to(at(x, y), at(x - 70.8, y + 130.3));
    builder.close();
    built(builder)
}

fn ring() -> Path<Pixels> {
    let mut builder = PathBuilder::fill();
    circle(&mut builder, 700.5, 220.25, 130.);
    circle(&mut builder, 700.5, 220.25, 92.5);
    built(builder)
}

fn stroke() -> Path<Pixels> {
    let mut builder = PathBuilder::stroke(px(3.5));
    builder.move_to(at(40.5, 700.5));
    builder.line_to(at(180.25, 470.75));
    builder.curve_to(at(520., 690.5), at(330., 380.));
    builder.line_to(at(960.75, 505.25));
    built(builder)
}

fn thin_stroke() -> Path<Pixels> {
    let mut builder = PathBuilder::stroke(px(1.));
    builder.move_to(at(20.25, 20.75));
    builder.line_to(at(980.5, 61.25));
    built(builder)
}

fn scene() -> Vec<OffscreenItem> {
    let red: Hsla = hsla(0.0, 0.8, 0.5, 0.6);
    let green: Hsla = hsla(0.33, 0.8, 0.4, 0.7);
    let blue: Hsla = hsla(0.6, 0.9, 0.55, 1.0);
    vec![
        OffscreenItem::Path(blob(90.5, 150.25), red),
        OffscreenItem::Path(blob(170.75, 200.5), blue),
        OffscreenItem::Path(ring(), green),
        OffscreenItem::Path(stroke(), blue),
        OffscreenItem::Path(thin_stroke(), red),
        OffscreenItem::Quad(
            Bounds {
                origin: at(230., 190.),
                size: size(px(520.), px(90.)),
            },
            hsla(0.15, 0.7, 0.6, 0.5),
        ),
        OffscreenItem::Path(blob(330.25, 210.75), green),
        OffscreenItem::Path(blob(610.5, 180.25), red),
    ]
}

fn renderer() -> Option<OffscreenRenderer> {
    let renderer = OffscreenRenderer::new(WIDTH, HEIGHT);
    if renderer.is_none() {
        println!("skipped: this machine has no Metal device of Apple family 7 or later");
    }
    renderer
}

#[test]
fn path_textures_keep_one_plain_textures_bytes() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let after = renderer.texture_bytes();
    let plain = renderer.single_sample_texture_bytes();
    assert!(plain >= u64::from(WIDTH * HEIGHT * 4));
    assert!(
        after.path_intermediate + after.path_msaa <= plain,
        "{after:?} is more than one texture of {plain} bytes"
    );
    assert_eq!(after.atlas, 0);

    renderer
        .add_atlas_image(16, 16)
        .expect("the atlas takes it");
    let with_atlas = renderer.texture_bytes();
    assert!(with_atlas.atlas >= 1024 * 1024 * 4, "{with_atlas:?}");
    assert_eq!(with_atlas.total(), after.total() + with_atlas.atlas);

    renderer.keep_msaa_in_memory();
    let before = renderer.texture_bytes();
    assert!(before.path_msaa >= 4 * u64::from(WIDTH * HEIGHT * 4));
    println!("texture bytes at {WIDTH} x {HEIGHT}: before {before:?}, after {after:?}");
}

#[test]
fn paths_draw_the_same_pixels_with_memoryless_msaa() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let memoryless = renderer.render(scene()).expect("renders");
    let again = renderer.render(scene()).expect("renders a second frame");
    renderer.keep_msaa_in_memory();
    let kept = renderer.render(scene()).expect("renders");

    assert!(kept.path_batches >= 2, "{} batches", kept.path_batches);
    let alphas = kept.bgra.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
    let painted = alphas.clone().filter(|alpha| *alpha > 0).count();
    let edges = alphas.filter(|alpha| matches!(alpha, 1..=100)).count();
    assert!(painted > 50_000, "{painted} pixels painted");
    assert!(edges > 100, "{edges} smoothed edge pixels");
    let differing = |other: &[u8]| {
        kept.bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    };
    assert_eq!(differing(&memoryless.bgra), 0, "first frame");
    assert_eq!(differing(&again.bgra), 0, "second frame");
    println!(
        "{painted} painted pixels ({edges} smoothed) in {} path batches, 0 differ",
        kept.path_batches
    );
}

#[test]
fn a_failed_frame_moves_the_msaa_texture_into_memory_for_good() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let memoryless = renderer.render(scene()).expect("renders");
    assert!(renderer.msaa_memoryless(), "a normal frame keeps it");
    assert!(
        !renderer.needs_repair(),
        "a normal frame asks for no repair"
    );

    renderer.mark_frame_failed();
    assert!(renderer.needs_repair());
    let repaired = renderer.render(scene()).expect("renders");
    assert!(!renderer.msaa_memoryless());
    assert!(!renderer.needs_repair());
    let kept = renderer.texture_bytes().path_msaa;
    assert!(kept >= 4 * u64::from(WIDTH * HEIGHT * 4), "{kept}");
    assert!(repaired.bgra == memoryless.bgra, "the pixels differ");

    let next = renderer.render(scene()).expect("renders a later frame");
    assert!(!renderer.msaa_memoryless(), "it stays in memory");
    assert!(next.bgra == memoryless.bgra, "the pixels differ");
}
