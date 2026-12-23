use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, App, Context, Entity, EntityId, Task, TestAppContext, VisualTestContext,
    Window,
};
use image::{Frame, RgbaImage};
use notchling_kit::ui::hsla;
use notchling_kit::{Appearance, Ink};

use super::{install_with, shared, BoundedImages, Data, Item, Key, Origin, RenderImage, SHARED};
use crate::chat::image_fit::{self, Fit, Room};
use crate::chat::svg_helper::Helper;

pub(crate) struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        SHARED.with(|shared| *shared.borrow_mut() = None);
    }
}

pub(crate) fn install_hidden(cx: &mut App) -> Installed {
    install_with(cx, 10, |_| false, stand_in("exit 1"), &[]);
    Installed
}

fn install_visible(cx: &mut App) -> Installed {
    install_with(cx, 10, |_| true, stand_in("exit 1"), &[]);
    Installed
}

fn stand_in(script: &str) -> Helper {
    let args = vec!["-c".into(), script.into()];
    Helper::new("/bin/sh".into(), args, Duration::from_secs(60))
}

fn cache() -> Entity<BoundedImages> {
    shared().expect("installed")
}

fn key(id: u64) -> Key {
    let room = Room {
        width: 4,
        height: 4,
        fit: Fit::Contain,
    };
    (Origin::Memory { id, of: None }, room)
}

fn picture() -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::new(4, 4))]))
}

pub(crate) fn hold(cx: &mut App, id: u64) {
    cache().update(cx, |cache, _| {
        cache.items.insert(key(id), Item::Done(Ok(picture())));
        cache.budget.finished(&key(id), 64);
    });
}

pub(crate) fn held(cx: &mut App) -> usize {
    cache().read(cx).budget.held().0
}

fn finish(cx: &mut App, id: u64) {
    cache().update(cx, |cache, cx| {
        let loading = Item::Loading {
            waiting: Default::default(),
            failed: None,
            _task: Task::ready(()),
        };
        cache.items.insert(key(id), loading);
        cache.finished(key(id), Ok(picture()), true, cx);
    });
}

fn wait(cx: &mut TestAppContext, seconds: u64) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn a_lone_picture_over_budget_goes_and_each_later_one_starts_its_own_sweep(
    cx: &mut TestAppContext,
) {
    let _installed = cx.update(install_hidden);
    cx.update(|cx| finish(cx, 1));
    assert_eq!(cx.update(held), 1);
    wait(cx, 1);
    assert_eq!(cx.update(held), 0, "one picture alone is still over budget");
    cx.update(|cx| {
        finish(cx, 2);
        finish(cx, 3);
    });
    wait(cx, 1);
    assert_eq!(cx.update(held), 1, "the third came after the mark");
    wait(cx, 1);
    assert_eq!(cx.update(held), 0);
    cx.update(|cx| hold(cx, 4));
    wait(cx, 5);
    assert_eq!(cx.update(held), 1, "nothing finished, nothing closed");
}

#[gpui::test]
fn closing_a_window_sweeps_what_nothing_draws(cx: &mut TestAppContext) {
    let _installed = cx.update(install_hidden);
    let window = cx.add_window(|_, _| Blank);
    cx.run_until_parked();
    cx.update(|cx| hold(cx, 1));
    wait(cx, 3);
    assert_eq!(cx.update(held), 1);
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("open");
    cx.run_until_parked();
    wait(cx, 1);
    assert_eq!(cx.update(held), 0);
}

#[gpui::test]
fn a_visible_window_has_to_draw_before_the_sweep(cx: &mut TestAppContext) {
    let _installed = cx.update(install_visible);
    let window = cx.add_window(|_, _| Blank);
    cx.run_until_parked();
    cx.update(|cx| finish(cx, 1));
    wait(cx, 5);
    assert_eq!(cx.update(held), 1, "the window has not drawn yet");
    let mark = cx.update(|cx| cache().update(cx, |cache, _| cache.budget.mark()));
    cx.update(|cx| {
        cache().update(cx, |cache, _| {
            for earlier in 0..mark {
                cache.sweeper.drew(earlier, window.into());
            }
        })
    });
    wait(cx, 1);
    assert_eq!(cx.update(held), 0);
}

#[gpui::test]
fn a_visible_window_that_never_draws_does_not_stop_later_sweeps(cx: &mut TestAppContext) {
    let _installed = cx.update(install_visible);
    let window = cx.add_window(|_, _| Blank);
    cx.run_until_parked();
    cx.update(|cx| finish(cx, 1));
    wait(cx, 12);
    assert_eq!(cx.update(held), 1, "it gave up and dropped nothing");
    assert!(cx.update(|cx| cache().update(cx, |cache, _| cache.sweeper.gave_up())));
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("open");
    cx.run_until_parked();
    wait(cx, 1);
    assert_eq!(cx.update(held), 0);
}

struct Shows {
    path: PathBuf,
    renders: Arc<AtomicUsize>,
}

impl Render for Shows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::SeqCst);
        div()
            .size_full()
            .child(super::file(&self.path, 10.0, 10.0, Fit::Contain).size_full())
    }
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nl-images-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

fn write_png(path: &Path, width: u32) {
    RgbaImage::new(width, 2)
        .save_with_format(path, image::ImageFormat::Png)
        .expect("written");
}

#[gpui::test]
fn a_picture_drawn_from_an_old_stamp_is_drawn_again_when_the_second_ends(cx: &mut TestAppContext) {
    let folder = scratch("stale");
    let path = folder.join("shot.png");
    write_png(&path, 2);
    let _installed = cx.update(install_hidden);
    let renders = Arc::new(AtomicUsize::new(0));
    let shows = Shows {
        path: path.clone(),
        renders: renders.clone(),
    };
    let (view, window): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| shows);
    window.run_until_parked();
    write_png(&path, 300);
    view.update(window, |_, cx| cx.notify());
    window.run_until_parked();
    let drawn = renders.load(Ordering::SeqCst);
    window.executor().advance_clock(Duration::from_secs(2));
    window.run_until_parked();
    assert!(renders.load(Ordering::SeqCst) > drawn);
    assert_eq!(
        image_fit::stamp_of(&path).0,
        image_fit::FileStamp::of(&path)
    );
    std::fs::remove_dir_all(&folder).ok();
}

const WHOLE: &str = "printf '\\010\\0\\0\\0\\010\\0\\0\\0'; head -c 256 /dev/zero";

const WAITS: [Duration; 3] = [
    Duration::from_millis(2),
    Duration::from_millis(10),
    Duration::from_millis(60),
];

struct Wide {
    path: PathBuf,
    side: f32,
}

impl Render for Wide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picture = super::file(&self.path, self.side, self.side, Fit::Contain);
        div().size_full().child(picture.size(px(self.side)))
    }
}

struct Failing {
    folder: PathBuf,
    runs: PathBuf,
}

impl Failing {
    fn new(cx: &mut TestAppContext, name: &str, then: &str) -> (Failing, Installed) {
        let folder = scratch(name);
        std::fs::write(folder.join("drawing.svg"), "<svg width='4' height='4'/>").expect("written");
        let runs = folder.join("runs");
        let script = format!("echo x >> '{}'; {then}", runs.display());
        let installed = cx.update(|cx| {
            install_with(cx, u64::MAX, |_| false, stand_in(&script), &WAITS);
            Installed
        });
        (Failing { folder, runs }, installed)
    }

    fn show<'a>(&self, cx: &'a mut TestAppContext, side: f32) -> &'a mut VisualTestContext {
        let shows = Wide {
            path: self.folder.join("drawing.svg"),
            side,
        };
        let (_, window) = cx.add_window_view(|_, _| shows);
        window.run_until_parked();
        window
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(&self.runs).map_or(0, |runs| runs.lines().count())
    }
}

fn pass(cx: &mut VisualTestContext) {
    for wait in WAITS {
        cx.executor().advance_clock(wait);
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_picture_whose_helper_dies_halfway_says_so_and_is_not_drawn_again(cx: &mut TestAppContext) {
    let halfway = "printf '\\010\\0\\0\\0\\010\\0\\0\\0half'; exit 9";
    let (failing, _installed) = Failing::new(cx, "halfway", halfway);
    let window = failing.show(cx, 200.0);
    assert!(window.debug_bounds(super::UNSHOWN).is_some());
    pass(window);
    assert_eq!(failing.runs(), 1);
    std::fs::remove_dir_all(&failing.folder).ok();
}

#[gpui::test]
fn a_small_picture_shows_a_sign_instead_of_the_words(cx: &mut TestAppContext) {
    let (failing, _installed) = Failing::new(cx, "small", "exit 9");
    let window = failing.show(cx, 40.0);
    assert!(window.debug_bounds(super::SIGN).is_some());
    assert!(window.debug_bounds(super::UNSHOWN).is_none());
    std::fs::remove_dir_all(&failing.folder).ok();
}

#[gpui::test]
fn a_drawing_cut_off_every_time_is_given_up_after_three_more_tries(cx: &mut TestAppContext) {
    let (failing, _installed) = Failing::new(cx, "cut", "kill -9 $$");
    let window = failing.show(cx, 200.0);
    assert!(window.debug_bounds(super::UNSHOWN).is_some());
    assert_eq!(failing.runs(), 1);
    pass(window);
    pass(window);
    assert_eq!(failing.runs(), 4);
    assert!(window.debug_bounds(super::UNSHOWN).is_some());
    std::fs::remove_dir_all(&failing.folder).ok();
}

#[gpui::test]
fn a_picture_that_comes_out_later_replaces_the_words_in_every_view(cx: &mut TestAppContext) {
    let marker = std::env::temp_dir().join(format!("nl-images-later-{}.ok", std::process::id()));
    std::fs::remove_file(&marker).ok();
    let then = format!("test -f '{}' || kill -9 $$; {WHOLE}", marker.display());
    let (failing, _installed) = Failing::new(cx, "later", &then);
    let mut other = cx.clone();
    let first = failing.show(cx, 200.0);
    let second = failing.show(&mut other, 200.0);
    assert!(first.debug_bounds(super::UNSHOWN).is_some());
    assert!(second.debug_bounds(super::UNSHOWN).is_some());
    std::fs::write(&marker, "").expect("written");
    pass(first);
    assert!(first.debug_bounds(super::UNSHOWN).is_none());
    assert!(second.debug_bounds(super::UNSHOWN).is_none());
    assert_eq!(failing.runs(), 2);
    std::fs::remove_file(&marker).ok();
    std::fs::remove_dir_all(&failing.folder).ok();
}

#[test]
fn the_words_and_the_sign_are_muted_in_both_appearances() {
    for appearance in [Appearance::Light, Appearance::Dark] {
        for sign in [false, true] {
            let mut face = super::face(sign, appearance);
            let muted = hsla(Ink::TextMuted.color(appearance));
            let ink = face.style().text.as_ref().and_then(|text| text.color);
            assert_eq!(ink, Some(muted), "{sign}");
        }
    }
}

#[gpui::test]
fn an_svg_from_memory_is_drawn_from_those_bytes_not_from_its_file(cx: &mut TestAppContext) {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>";
    let script = format!(
        "dd bs=1 count=8 of=/dev/null 2>/dev/null; test \"$(cat)\" = \"{svg}\" || exit 1; {WHOLE}"
    );
    let _installed = cx.update(|cx| {
        install_with(cx, 10, |_| false, stand_in(&script), &[]);
        Installed
    });
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Svg, svg.as_bytes().to_vec());
    let origin = Origin::Memory {
        id: image.id(),
        of: Some(scratch("svg").join("gone.svg")),
    };
    let key = (origin, key(0).1);
    let view = EntityId::from(1u64);
    cx.update(|cx| {
        cache().update(cx, |cache, cx| {
            let data = Data::Memory(Arc::new(image));
            let item = cache.start(key.clone(), data, view, cx);
            cache.items.insert(key.clone(), item);
            cache.budget = crate::chat::image_budget::Budget::new(u64::MAX, 8);
        })
    });
    cx.run_until_parked();
    let width = cx.update(|cx| match cache().read(cx).items.get(&key) {
        Some(Item::Done(Ok(image))) => Some(image.size(0).width.0),
        _ => None,
    });
    assert_eq!(width, Some(8));
}
