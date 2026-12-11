use notchling_locale as t;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::chat::remote_control::Action;
use crate::chat::run_command::RunHow;
use gpui::{
    canvas, div, img, prelude::*, px, AnyElement, App, Context, CursorStyle, DragMoveEvent,
    EmptyView, ImageFormat, ObjectFit, SharedString, WeakEntity, Window,
};
use notchling_kit::labels::Corner;
use notchling_kit::metric::RADIUS_MD;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, hsla, icon, icon_button, label, KitPart, KitStyled};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};

use super::diff_panel::{self, DiffState};
use super::render_map::WindowRegion;
use super::ChatView;
use crate::chat::file_panel::{self, Body, Code, Loaded, Pic};
use crate::chat::html_preview::HtmlView;
use crate::chat::markdown_cache::Cache as MarkdownCache;
use crate::chat::page_panel::{
    artifact_link, decide, dragged_width, panel_width, subtitle, ArtifactLink, Frame, Opens,
    DEFAULT_WIDTH,
};
use crate::mac::gate;
use crate::pages::local;
use crate::pages::web::{PanelHooks, PanelPage, PanelWeb};
use crate::pages::window::AppPagesDir;
use crate::search::panel::app_library;

pub const PAGE_ENV: &str = "NOTCHLING_RENDER_PAGE";

pub const FILE_ENV: &str = "NOTCHLING_RENDER_FILE";

pub const ROWS_ENV: &str = "NOTCHLING_RENDER_FILE_ROWS";

pub const HTML_ENV: &str = "NOTCHLING_RENDER_HTML";

const HEADER: f32 = 36.0;

struct PanelEdge;

pub struct Shown {
    pub opens: Opens,
    pub title: String,
    pub subtitle: String,
    pub link: String,
    pub error: Option<String>,
    pub file: Option<FileState>,
    pub diff: Option<DiffState>,
    pub html: Option<HtmlView>,
}

pub struct FileState {
    pub path: PathBuf,
    pub loaded: Loaded,
    image: Option<Arc<gpui::Image>>,
    pub(super) loading: bool,
    pub(super) paging: bool,
    pub(super) opened: BTreeMap<usize, Code>,
}

impl FileState {
    pub(super) fn read(path: &Path) -> FileState {
        let loaded = file_panel::load(path);
        let image = match &loaded.body {
            Body::Image { format, bytes } => Some(Arc::new(gpui::Image::from_bytes(
                match format {
                    Pic::Png => ImageFormat::Png,
                    Pic::Jpeg => ImageFormat::Jpeg,
                    Pic::Gif => ImageFormat::Gif,
                    Pic::Webp => ImageFormat::Webp,
                    Pic::Bmp => ImageFormat::Bmp,
                    Pic::Tiff => ImageFormat::Tiff,
                    Pic::Svg => ImageFormat::Svg,
                },
                bytes.clone(),
            ))),
            _ => None,
        };
        FileState {
            path: path.to_path_buf(),
            loaded,
            image,
            loading: false,
            paging: false,
            opened: BTreeMap::new(),
        }
    }

    pub(super) fn pending(path: &Path) -> FileState {
        FileState {
            path: path.to_path_buf(),
            loaded: Loaded {
                stamp: None,
                body: Body::Loading,
            },
            image: None,
            loading: true,
            paging: false,
            opened: BTreeMap::new(),
        }
    }

    pub(super) fn paging(&self) -> bool {
        self.paging
    }

    pub(super) fn opened_row(&self, number: usize) -> Option<&Code> {
        self.opened.get(&number)
    }
}

pub struct State {
    pub shown: Option<Shown>,
    pub width: f32,
    pub(super) web: Rc<RefCell<Option<PanelWeb>>>,
    pub render_only: bool,
    pub(super) asked: u64,
    drawn_width: Cell<f32>,
    pub(super) edit: Option<super::file_edit::EditState>,
    pub(super) reveal: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            shown: None,
            width: DEFAULT_WIDTH,
            web: Rc::new(RefCell::new(None)),
            render_only: false,
            asked: 0,
            drawn_width: Cell::new(DEFAULT_WIDTH),
            edit: None,
            reveal: false,
        }
    }
}

impl State {
    pub fn preview(&mut self, id: &str) {
        let pages = crate::pages::renders::pages();
        let opens = match pages.iter().find(|p| p.id == id || p.folder == id) {
            Some(page) => Opens::Saved(Box::new(page.clone())),
            None => Opens::Live(ArtifactLink {
                id: id.to_owned(),
                code: false,
            }),
        };
        self.render_only = true;
        self.shown = Some(shown(opens, true));
    }

    pub fn preview_file(&mut self, path: &str) {
        self.render_only = true;
        let path = PathBuf::from(path);
        let opens = match file_panel::opens(&path) {
            opens @ Opens::Html(_) => opens,
            _ => Opens::File(path),
        };
        self.shown = Some(shown(opens, true));
    }

    pub fn attach_html(&mut self, html: HtmlView) {
        if let Some(shown) = self.shown.as_mut() {
            shown.html = Some(html);
        }
    }

    pub fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    pub fn asked(&self) -> u64 {
        self.asked
    }

    pub fn take_keys_back(&self) {
        if let Some(web) = self.web.borrow().as_ref() {
            web.take_keys_back();
        }
    }

    pub fn shown_width(&self) -> f32 {
        self.drawn_width.get()
    }

    pub(super) fn set_shown_width(&self, width: f32) {
        self.drawn_width.set(width);
    }
}

fn shown(opens: Opens, sync: bool) -> Shown {
    let (title, link) = match &opens {
        Opens::Saved(page) => (page.title.clone(), page.link.clone()),
        Opens::Live(link) => (t::chat::panel_artifact().to_owned(), link.live_url()),
        Opens::Antigravity(url) => (t::chat::panel_antigravity().to_owned(), url.clone()),
        Opens::File(path) | Opens::Html(path) => (file_panel::title(path), String::new()),
        Opens::Diff(_) | Opens::Folder(_) | Opens::System(_) | Opens::Browser => {
            (String::new(), String::new())
        }
    };
    let file = match &opens {
        Opens::File(path) if sync => Some(FileState::read(path)),
        Opens::File(path) => Some(FileState::pending(path)),
        _ => None,
    };
    let html = match &opens {
        Opens::Html(path) => Some(HtmlView::file(path.clone(), home().as_deref())),
        _ => None,
    };
    let subtitle = match (&opens, &file, &html) {
        (Opens::File(path), Some(f), _) if !f.loading => {
            file_panel::subtitle(path, home().as_deref(), &f.loaded.body)
        }
        (_, _, Some(h)) => h.page_subtitle.clone(),
        _ => subtitle(&opens),
    };
    Shown {
        subtitle,
        opens,
        title,
        link,
        error: None,
        file,
        diff: None,
        html,
    }
}

pub(super) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

pub fn follow_link(url: &str, window: &mut Window, cx: &mut App) {
    match window.root::<ChatView>() {
        Some(Some(chat)) => chat.update(cx, |view, cx| view.open_link(url.to_owned(), window, cx)),
        _ => cx.open_url(url),
    }
}

pub fn right_click_path(
    path: &str,
    at: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(Some(chat)) = window.root::<ChatView>() {
        let path = path.to_owned();
        chat.update(cx, |view, cx| view.open_copy_menu_for_path(at, path, cx));
    }
}

pub fn open_file_in_chat(path: &Path, window: &mut Window, cx: &mut App) -> bool {
    match window.root::<ChatView>() {
        Some(Some(chat)) => {
            chat.update(cx, |view, cx| {
                view.open_path(path.to_path_buf(), window, cx)
            });
            true
        }
        _ => false,
    }
}

pub fn run_in_chat(command: &str, how: RunHow, window: &mut Window, cx: &mut App) {
    if let Some(Some(chat)) = window.root::<ChatView>() {
        chat.update(cx, |view, cx| view.run_command(command, how, cx));
    }
}

impl ChatView {
    pub(super) fn open_link(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let files = !self.selected_refused(Action::Files);
        let folder = self
            .selected_session()
            .filter(|_| files)
            .map(|s| s.agent.cwd.clone())
            .unwrap_or_default();
        let whole = Path::new(&url);
        if files && whole.is_absolute() && whole.exists() {
            self.open_path(whole.to_path_buf(), window, cx);
            return;
        }
        if files {
            if let Some(path) = crate::chat::drops::local_link(&url, &folder) {
                self.open_path(path, window, cx);
                return;
            }
        }
        if url.starts_with('/') {
            return;
        }
        if artifact_link(&url).is_none() {
            if url.contains("://") || url.starts_with("mailto:") {
                cx.open_url(&url);
            }
            return;
        }
        self.page.asked += 1;
        let asked = self.page.asked;
        let library = app_library(cx);
        cx.spawn_in(window, async move |this, cx| {
            let pages = cx
                .background_executor()
                .spawn(async move { library.pages().map(|l| l.pages).unwrap_or_default() })
                .await;
            this.update_in(cx, |view, window, cx| {
                if view.page.asked == asked {
                    view.show_page(decide(&url, &pages), &url, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn open_remote_panel(&mut self, url: String, cx: &mut Context<Self>) {
        cx.spawn(async move |_, cx| {
            cx.update(|cx| match crate::mac::shell::chat_window(cx) {
                Some(handle) => {
                    let again = url.clone();
                    let shown = handle.update(cx, move |view, window, cx| {
                        view.show_page(Opens::Antigravity(url), "", window, cx);
                    });
                    if shown.is_err() {
                        cx.open_url(&again);
                    }
                }
                None => cx.open_url(&url),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn show_page(
        &mut self,
        opens: Opens,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &opens {
            Opens::Browser => {
                cx.open_url(url);
                return;
            }
            Opens::Folder(path) | Opens::System(path) => {
                cx.open_with_system(path);
                return;
            }
            _ => {}
        }
        self.page.web.borrow_mut().take();
        let mut page = shown(opens, self.page.render_only);
        self.page.reveal = false;
        let keeps_edit = matches!((&page.opens, self.page.edit.as_ref()), (Opens::File(path), Some(edit)) if *path == edit.path);
        if !keeps_edit {
            self.file_end_edit(cx);
        }
        if !self.page.render_only
            && matches!(
                page.opens,
                Opens::Saved(_) | Opens::Live(_) | Opens::Antigravity(_) | Opens::Html(_)
            )
        {
            match self.make_web(&page.opens, window, cx) {
                Ok(web) => *self.page.web.borrow_mut() = Some(web),
                Err(e) => page.error = Some(e),
            }
        }
        let loads = page
            .file
            .as_ref()
            .filter(|f| f.loading)
            .map(|f| f.path.clone());
        self.page.shown = Some(page);
        if let Some(path) = loads {
            self.load_file(path, cx);
        }
        cx.notify();
    }

    pub(super) fn refresh_file(&mut self, cx: &mut Context<Self>) {
        let stale = match self.page.shown.as_mut() {
            Some(Shown {
                file: Some(file), ..
            }) if !file.loading && file_panel::stamp(&file.path) != file.loaded.stamp => {
                file.loading = true;
                Some(file.path.clone())
            }
            _ => None,
        };
        if let Some(path) = stale {
            self.load_file(path, cx);
        }
        self.refresh_html(cx);
    }

    pub(super) fn web_hooks(&self, cx: &mut Context<Self>) -> PanelHooks {
        let asked = self.page.asked;
        let weak = cx.weak_entity();
        let titles = cx.to_async();
        let links = cx.to_async();
        PanelHooks {
            title: Box::new(move |title| {
                let weak = weak.clone();
                titles
                    .spawn(async move |cx| {
                        weak.update(cx, |view, cx| {
                            let live = matches!(
                                view.page.shown.as_ref().map(|s| &s.opens),
                                Some(Opens::Live(_))
                            );
                            if let (true, true, Some(shown)) =
                                (live, view.page.asked == asked, view.page.shown.as_mut())
                            {
                                shown.title = title;
                                cx.notify();
                            }
                        })
                        .ok();
                    })
                    .detach();
            }),
            leave: Box::new(move |url| {
                links
                    .spawn(async move |cx| {
                        cx.update(|cx| cx.open_url(&url)).ok();
                    })
                    .detach();
            }),
        }
    }

    fn make_web(
        &self,
        opens: &Opens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PanelWeb, String> {
        let hooks = self.web_hooks(cx);
        match opens {
            Opens::Html(path) => self.make_html_web(path, window, cx),
            Opens::Saved(page) => {
                let pages_dir = cx
                    .try_global::<AppPagesDir>()
                    .map(|d| d.0.clone())
                    .ok_or(t::chat::panel_no_pages_folder())?;
                let path = local::inside(&pages_dir, Path::new(&page.path))?;
                let source = local::source_for(&path)?;
                PanelWeb::open(window, PanelPage::Local(&source), hooks)
            }
            Opens::Live(link) => PanelWeb::open(window, PanelPage::Live(&link.live_url()), hooks),
            Opens::Antigravity(url) => PanelWeb::open(window, PanelPage::Antigravity(url), hooks),
            _ => Err(t::chat::panel_not_a_page().to_owned()),
        }
    }

    pub(super) fn close_page(&mut self, cx: &mut Context<Self>) {
        self.file_end_edit(cx);
        self.page.asked += 1;
        self.page.shown = None;
        self.page.web.borrow_mut().take();
        super::select::clear();
        self.details_hidden = false;
        self.git_ask(crate::chat::git::Why::Opened, cx);
        cx.notify();
    }

    fn drag_edge(&mut self, event: &DragMoveEvent<PanelEdge>, cx: &mut Context<Self>) {
        let area = event.bounds;
        self.page.width = dragged_width(
            f32::from(event.event.position.x),
            f32::from(area.left()),
            f32::from(area.right()),
        );
        cx.notify();
    }
}

pub(super) fn resize_edge() -> gpui::Stateful<gpui::Div> {
    div()
        .id("page-panel-edge")
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-8.0))
        .w(px(9.0))
        .cursor(CursorStyle::ResizeLeftRight)
        .on_drag(PanelEdge, |_, _, _, cx| cx.new(|_| EmptyView))
}

pub fn follows_edge<E: InteractiveElement>(element: E, cx: &mut Context<ChatView>) -> E {
    element.on_drag_move::<PanelEdge>(cx.listener(|this, event, _, cx| this.drag_edge(event, cx)))
}

fn web_page(view: &ChatView, shown: &Shown, a: Appearance) -> AnyElement {
    let note = match (&shown.error, &shown.opens) {
        (Some(error), _) => error.clone(),
        (None, Opens::Live(_)) => t::chat::panel_opening_live().to_owned(),
        (None, Opens::Antigravity(_)) => t::chat::panel_opening_antigravity().to_owned(),
        (None, _) if shown.html.is_some() => t::chat::panel_opening_page().to_owned(),
        (None, _) => t::chat::panel_opening_saved().to_owned(),
    };
    let ink = if shown.error.is_some() {
        Ink::Expired
    } else {
        Ink::TextMuted
    };
    let web = view.page.web.clone();
    let visible = !view.page_covered && shown.error.is_none();
    if !visible {
        if let Some(web) = web.borrow().as_ref() {
            web.hide();
        }
    }
    div()
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .child(label(&note, TypeRole::Meta, ink, a))
        .child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds, window, _| {
                    if let Some(web) = web.borrow().as_ref() {
                        let frame = Frame {
                            x: f32::from(bounds.origin.x).into(),
                            y: f32::from(bounds.origin.y).into(),
                            width: f32::from(bounds.size.width).into(),
                            height: f32::from(bounds.size.height).into(),
                        };
                        web.place(frame, visible, window.scale_factor().into());
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

const FILE_PAD: f32 = 16.0;
const CHUNK_LINES: usize = 80;

fn file_body(
    file: &FileState,
    masked: bool,
    width: f32,
    markdown: &RefCell<MarkdownCache>,
    chat: WeakEntity<ChatView>,
    a: Appearance,
    cx: &App,
) -> AnyElement {
    let key = format!("file-panel-{}", file.path.display());
    let note = |text: &str, ink: Ink| label(text, TypeRole::Meta, ink, a).into_any_element();
    let mut cut = false;
    let hidden = masked
        .then(|| super::file_edit::shown_text(&file.loaded.body))
        .flatten()
        .map(notchling_engine::file_edit::mask_values);
    let content: AnyElement = match &file.loaded.body {
        _ if hidden.is_some() => {
            let text = hidden.unwrap_or_default();
            div()
                .w_full()
                .kit_type(TypeRole::Mono)
                .ink(Ink::Text, a)
                .child(super::markdown::plain(
                    &format!("{key}-masked"),
                    &super::markdown::Sel::File,
                    text.trim_end(),
                    a,
                ))
                .into_any_element()
        }
        Body::Markdown { text, cut: c } => {
            cut = *c;
            let folder = file_panel::folder_of(&file.path);
            let message = markdown
                .borrow_mut()
                .message(&key, text, &folder.to_string_lossy());
            super::markdown::render(&key, &super::markdown::Sel::File, &message, a, cx)
                .into_any_element()
        }
        Body::Text { text, cut: c } => {
            cut = *c;
            if text.is_empty() {
                note(t::chat::panel_file_empty(), Ink::TextMuted)
            } else {
                let lines: Vec<&str> = text.split_inclusive('\n').collect();
                div()
                    .w_full()
                    .kit_type(TypeRole::Mono)
                    .ink(Ink::Text, a)
                    .flex()
                    .flex_col()
                    .children(lines.chunks(CHUNK_LINES).enumerate().map(|(i, chunk)| {
                        super::markdown::plain(
                            &format!("{key}-t{i}"),
                            &super::markdown::Sel::File,
                            chunk.concat().trim_end(),
                            a,
                        )
                    }))
                    .into_any_element()
            }
        }
        Body::Image { bytes, .. } => match &file.image {
            Some(image) => {
                let (w, h) = crate::chat::image_size::size(&bytes[..bytes.len().min(64 * 1024)])
                    .unwrap_or((4, 3));
                let room = (width - 2.0 * FILE_PAD).max(40.0);
                let shown_w = room.min(w.max(1) as f32);
                let shown_h = shown_w * h as f32 / w.max(1) as f32;
                div()
                    .w(px(shown_w))
                    .h(px(shown_h))
                    .rounded(px(RADIUS_MD))
                    .border(px(1.0))
                    .border_color(hsla(Ink::Hairline.color(a)))
                    .overflow_hidden()
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element()
            }
            None => note(t::chat::panel_picture_unshown(), Ink::TextMuted),
        },
        Body::Other => {
            let path = file.path.clone();
            let reveal = file.path.clone();
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.0))
                .child(note(t::chat::panel_file_unshown(), Ink::TextMuted))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            button(
                                "file-panel-open-default",
                                t::chat::panel_open_default(),
                                ButtonKind::Secondary,
                                PartState::Rest,
                                a,
                            )
                            .on_click(move |_, _, cx| cx.open_with_system(&path)),
                        )
                        .child(
                            button(
                                "file-panel-reveal",
                                t::chat::panel_show_in_finder(),
                                ButtonKind::Secondary,
                                PartState::Rest,
                                a,
                            )
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                        ),
                )
                .into_any_element()
        }
        Body::Code(code) => {
            cut = code.cut;
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(super::file_view::invalid_note(code, a))
                .child(super::file_view::code(&key, code, a))
                .into_any_element()
        }
        Body::Jsonl(j) => super::file_view::jsonl(&key, file, j, chat.clone(), a),
        Body::Loading => div().into_any_element(),
        Body::Missing(why) => note(why, Ink::Expired),
    };
    div()
        .id(SharedString::from(format!("{key}-scroll")))
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .p(px(FILE_PAD))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(super::select::listener(chat))
                .child(content)
                .when(cut, |d| {
                    d.child(label(
                        t::chat::panel_file_cut(),
                        TypeRole::Meta,
                        Ink::TextMuted,
                        a,
                    ))
                }),
        )
        .into_any_element()
}

pub fn render(
    view: &ChatView,
    a: Appearance,
    window: &Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let shown = view.page.shown.as_ref()?;
    let sidebar = view.sidebar_width();
    let available = f32::from(window.viewport_size().width) - sidebar;
    let width = panel_width(view.page.width, available);
    view.page.drawn_width.set(width);

    let html_page = shown.html.as_ref().is_some_and(HtmlView::is_page);
    let file_path = shown
        .file
        .as_ref()
        .map(|f| f.path.clone())
        .or_else(|| shown.html.as_ref().map(|h| h.path.clone()));
    let is_diff = shown.diff.is_some();
    let is_file = file_path.is_some() || is_diff;
    let reveal_target = crate::chat::page_panel::reveal_target(file_path.as_deref(), &shown.opens);
    let subtitle = match &shown.html {
        Some(html) if html.is_page() => html.page_subtitle.clone(),
        _ => shown.subtitle.clone(),
    };

    let mark = gate::tip_text(
        div().id("page-panel-mark").flex_shrink_0().child(icon(
            if is_file { Icon::File } else { Icon::Page },
            12.0,
            Ink::AccentText,
            a,
        )),
        subtitle.into(),
        a,
    );
    let title = label(&shown.title, TypeRole::Label, Ink::Text, a)
        .flex_1()
        .min_w(px(0.0))
        .elide();
    let title = match reveal_target.clone() {
        Some(path) => {
            let tip = if file_path.is_some() {
                t::chat::panel_show_in_finder()
            } else {
                t::chat::panel_show_folder()
            };
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .child(gate::tip_text(
                    div()
                        .id("page-panel-title")
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .cursor_pointer()
                        .child(title)
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    tip.into(),
                    a,
                ))
                .into_any_element()
        }
        None => title.into_any_element(),
    };
    let tool = |id: &'static str, shape: Icon, tip: &'static str| {
        gate::tip_text(
            icon_button(id, shape, ButtonKind::Ghost, PartState::Rest, a),
            tip.into(),
            a,
        )
        .flex_shrink_0()
    };
    let web_for_reload = view.page.web.clone();
    let refresh = (!is_file || html_page).then(|| {
        tool("page-panel-refresh", Icon::Resume, t::chat::panel_reload()).on_click(
            move |_, _, _| {
                if let Some(web) = web_for_reload.borrow().as_ref() {
                    web.reload();
                }
            },
        )
    });
    let browser = (!shown.link.is_empty()).then(|| {
        let link = shown.link.clone();
        tool(
            "page-panel-browser",
            Icon::Web,
            t::chat::panel_open_browser(),
        )
        .on_click(move |_, _, cx| cx.open_url(&link))
    });
    let reveal = reveal_target.map(|path| {
        tool(
            "page-panel-reveal",
            Icon::Folder,
            t::chat::panel_show_in_finder(),
        )
        .on_click(move |_, _, cx| cx.reveal_path(&path))
    });
    let copy_path = file_path.clone().map(|path| {
        tool(
            "page-panel-copy-path",
            Icon::Copy,
            t::chat::panel_copy_path(),
        )
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                path.to_string_lossy().into_owned(),
            ))
        })
    });
    let open_with = file_path.clone().map(|path| {
        tool(
            "page-panel-open",
            Icon::Expand,
            t::chat::panel_open_default(),
        )
        .on_click(move |_, _, cx| cx.open_with_system(&path))
    });
    let editing = shown.file.as_ref().and_then(|f| view.file_editing(&f.path));
    let secret = shown
        .file
        .as_ref()
        .is_some_and(|f| notchling_engine::file_edit::is_secret(&f.path));
    let values_hidden = match editing {
        Some(edit) => edit.values_hidden(),
        None => !view.page.reveal,
    };
    let eye = secret.then(|| {
        tool(
            "page-panel-values",
            if values_hidden {
                Icon::Eye
            } else {
                Icon::EyeOff
            },
            if values_hidden {
                t::chat::panel_show_values()
            } else {
                t::chat::panel_hide_values()
            },
        )
        .on_click(cx.listener(|this, _, window, cx| this.toggle_values(window, cx)))
    });
    let edit_tools: Vec<AnyElement> = match editing {
        Some(_) => vec![
            tool("page-panel-revert", Icon::Resume, t::chat::panel_revert())
                .on_click(cx.listener(|this, _, _, cx| this.file_revert_edit(cx)))
                .into_any_element(),
            tool("page-panel-save", Icon::Check, t::chat::panel_save())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.file_save_edit(notchling_engine::file_edit::Overwrite::IfUnchanged, cx)
                }))
                .into_any_element(),
            tool(
                "page-panel-edit-done",
                Icon::Done,
                t::chat::panel_edit_done(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.file_end_edit(cx)))
            .into_any_element(),
        ],
        None => shown
            .file
            .as_ref()
            .filter(|f| {
                !html_page && shown.diff.is_none() && super::file_edit::can_edit(&f.loaded.body)
            })
            .map(|_| {
                tool("page-panel-edit", Icon::Edit, t::chat::panel_edit())
                    .on_click(cx.listener(|this, _, window, cx| this.file_start_edit(window, cx)))
                    .into_any_element()
            })
            .into_iter()
            .collect(),
    };
    let looks = shown
        .html
        .as_ref()
        .map(|html| super::html_panel::looks(html, a, cx));
    let back = tool(
        "page-panel-back",
        Icon::Close,
        if is_file {
            t::chat::panel_close()
        } else {
            t::chat::panel_back_to_details()
        },
    )
    .on_click(cx.listener(|this, _, _, cx| this.close_page(cx)));
    let header = div()
        .h(px(HEADER))
        .flex_shrink_0()
        .pl(px(12.0))
        .pr(px(6.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(mark)
        .child(title)
        .children(looks)
        .children(eye)
        .children(edit_tools)
        .children(refresh)
        .children(browser)
        .children(copy_path)
        .children(reveal)
        .children(open_with)
        .child(back);

    let hint = matches!(shown.opens, Opens::Antigravity(_)).then(|| {
        div().flex_shrink_0().px(px(12.0)).py(px(6.0)).child(label(
            t::chat::panel_antigravity_hint(),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ))
    });
    let page = match (shown.file.as_ref(), shown.diff.as_ref()) {
        _ if html_page => web_page(view, shown, a),
        (_, Some(diff)) => diff_panel::body(diff, cx.entity().downgrade(), a),
        (Some(file), None) => match view.file_editing(&file.path) {
            Some(edit) => {
                super::file_edit::body(edit, f32::from(window.viewport_size().height), a, cx)
            }
            None => file_body(
                file,
                secret && !view.page.reveal,
                width,
                &view.parts.conversation.read(cx).s.markdown,
                cx.entity().downgrade(),
                a,
                cx,
            ),
        },
        (None, None) => web_page(view, shown, a),
    };

    let takes_open = shown.file.is_some() || shown.html.is_some();
    Some(
        div()
            .relative()
            .when(takes_open, |panel| {
                panel
                    .group(super::drop::OPEN_GROUP)
                    .on_drop::<gpui::ExternalPaths>(cx.listener(
                        |this, paths: &gpui::ExternalPaths, w, cx| {
                            this.open_dropped(paths.paths(), w, cx);
                        },
                    ))
            })
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .fill(Ink::Window, a)
            .border_l(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .flex()
            .flex_col()
            .child(header)
            .child(div().h(px(1.0)).flex_shrink_0().fill(Ink::Hairline, a))
            .children(hint)
            .child(page)
            .child(resize_edge())
            .when(takes_open, |panel| {
                panel.child(super::drop::open_hint(view.drop_open_preview, a))
            })
            .window_region(a, cx)
            .part_at(
                if is_file { "File Panel" } else { "Page Panel" },
                Corner::TopTrailing,
                a,
                cx,
            )
            .into_any_element(),
    )
}
