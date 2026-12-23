use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, App, Context, Entity, EntityId, Task, TestAppContext, VisualTestContext,
    Window,
};
use image::{Frame, RgbaImage};

use super::{install_with, shared, BoundedImages, Data, Item, Key, Origin, RenderImage, SHARED};
use crate::chat::image_fit::{self, Fit, Room};

pub(crate) struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        SHARED.with(|shared| *shared.borrow_mut() = None);
    }
}

pub(crate) fn install_hidden(cx: &mut App) -> Installed {
    install_with(cx, 10, |_| false);
    Installed
}

fn install_visible(cx: &mut App) -> Installed {
    install_with(cx, 10, |_| true);
    Installed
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
            _task: Task::ready(()),
        };
        cache.items.insert(key(id), loading);
        cache.finished(key(id), Ok(picture()), cx);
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

#[gpui::test]
fn an_svg_from_memory_is_drawn_from_those_bytes_not_from_its_file(cx: &mut TestAppContext) {
    let _installed = cx.update(install_hidden);
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>";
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
            let item = BoundedImages::start(key.clone(), data, view, cx);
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
