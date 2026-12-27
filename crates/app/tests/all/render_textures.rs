#![cfg(target_os = "macos")]

use gpui::{
    hsla, point, px, size, Bounds, Hsla, OffscreenItem, OffscreenRenderer, Path, PathBuilder,
    Pixels, Point,
};
use notchling_platform::graphics;
use std::time::{Duration, Instant};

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
    renderer.render(scene()).expect("renders");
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
    renderer.render(scene()).expect("renders");
    let before = renderer.texture_bytes();
    assert!(before.path_msaa >= 4 * u64::from(WIDTH * HEIGHT * 4));
    println!("texture bytes at {WIDTH} x {HEIGHT}: before {before:?}, after {after:?}");
}

fn only_a_quad() -> Vec<OffscreenItem> {
    let bounds = Bounds {
        origin: at(20., 20.),
        size: size(px(300.), px(200.)),
    };
    vec![OffscreenItem::Quad(bounds, hsla(0.5, 0.5, 0.5, 1.0))]
}

#[test]
fn path_textures_live_from_the_first_path_until_the_window_is_hidden() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let bytes = |renderer: &OffscreenRenderer| renderer.texture_bytes().total();
    let buffer = renderer.instance_buffer_bytes();
    assert_eq!(bytes(&renderer), 0, "a new window has none");
    renderer.render(only_a_quad()).expect("renders");
    assert_eq!(bytes(&renderer), 0, "a frame without paths needs none");

    let first = renderer.render(scene()).expect("renders");
    let shown = bytes(&renderer);
    assert!(shown >= u64::from(WIDTH * HEIGHT * 4), "{shown}");
    renderer.shown_on(Some(1));
    assert_eq!(bytes(&renderer), shown, "a visible window keeps them");

    for _ in 0..3 {
        renderer.shown_on(None);
        assert_eq!(bytes(&renderer), 0, "a hidden window has none");
        let back = renderer.render(scene()).expect("renders when it is back");
        assert!(back.bgra == first.bgra, "the pixels differ");
        assert_eq!(bytes(&renderer), shown);
    }
    renderer.shown_on(None);
    renderer.present(scene());
    assert_eq!(
        bytes(&renderer),
        shown,
        "a window's own draw makes them too"
    );
    assert_eq!(
        renderer.instance_buffer_bytes(),
        buffer,
        "a missing texture must not count as a scene too large"
    );
    println!("path texture bytes at {WIDTH} x {HEIGHT}: shown {shown}, hidden 0");
}

#[test]
fn a_resized_window_draws_paths_at_its_new_size() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let first = renderer.render(scene()).expect("renders");
    renderer.resize(WIDTH + 400, HEIGHT + 300);
    assert_eq!(renderer.texture_bytes().total(), 0, "the old ones are gone");
    let larger = renderer.render(scene()).expect("renders larger");
    let row = |frame: &[u8], width: u32, y: u32| -> Vec<u8> {
        let from = (y * width * 4) as usize;
        frame[from..from + (WIDTH * 4) as usize].to_vec()
    };
    for y in 0..HEIGHT {
        assert!(
            row(&larger.bgra, WIDTH + 400, y) == row(&first.bgra, WIDTH, y),
            "row {y} is drawn at another scale"
        );
    }
    renderer.resize(WIDTH, HEIGHT);
    let again = renderer.render(scene()).expect("renders");
    assert!(again.bgra == first.bgra, "the pixels differ");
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

#[test]
fn the_gpu_counter_falls_when_a_hidden_window_gives_its_textures_back() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.resize(5000, 4000);
    renderer.render(scene()).expect("renders");
    let textures = renderer.texture_bytes().total();
    let gpu = || graphics::usage().expect("macOS counts it").gpu;
    let shown = gpu();
    assert!(shown >= textures, "{shown} with {textures} of textures");
    renderer.shown_on(None);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut hidden = gpu();
    while hidden + textures / 4 * 3 > shown && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        hidden = gpu();
    }
    println!("gpu bytes: {shown} shown, {hidden} hidden, {textures} of textures");
    assert!(
        hidden + textures / 4 * 3 <= shown,
        "{shown} shown, {hidden} hidden, {textures} of textures"
    );
}

#[test]
#[ignore = "waits and prints what frames cost; run it by hand, alone"]
fn what_frames_cost() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let say = |when: &str, renderer: &OffscreenRenderer| {
        let usage = graphics::usage().expect("macOS counts it");
        println!(
            "MB {when}: gpu {:.1}, surfaces {:.1}, textures {:.1}",
            usage.gpu as f64 / 1e6,
            usage.surfaces as f64 / 1e6,
            renderer.texture_bytes().total() as f64 / 1e6
        );
    };
    let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    let idle = |renderer: &OffscreenRenderer| {
        for ms in [500, 1000, 1500] {
            wait(ms);
            say("  then idle", renderer);
        }
    };
    say("start", &renderer);
    for (width, height) in [(WIDTH, HEIGHT), (2800, 1900)] {
        renderer.resize(width, height);
        for n in 1..=3 {
            renderer.present(only_a_quad());
            wait(50);
            say(
                &format!("{width} x {height}, frame {n}, no paths"),
                &renderer,
            );
        }
        idle(&renderer);
        renderer.present(scene());
        wait(50);
        say(
            &format!("{width} x {height}, a frame with paths"),
            &renderer,
        );
        idle(&renderer);
    }
    renderer.shown_on(None);
    say("hidden", &renderer);
    idle(&renderer);
    renderer.present(only_a_quad());
    wait(50);
    say("back, a frame without paths", &renderer);
}
