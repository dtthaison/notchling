use std::sync::Arc;
use std::time::Duration;

use gpui::{div, prelude::*, px, Context, Div, Entity, SharedString, Stateful};
use notchling_engine::github::needs::Feature;
use notchling_kit::metric::{SIDE_PADDING, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label, KitStyled, TextEditor};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::github::{self, Flow, Org, Page, Pending, CHOICES};
use super::model::Tab;
use super::store::Accounts;
use super::view::AccountsView;
use crate::acting::Request;

const POLL: Duration = Duration::from_secs(3);
const POLLS: u32 = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Form {
    #[default]
    None,
    Create,
    Link,
    Paste,
    Forget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Refresh,
    Browser,
}

pub(super) struct Editors {
    first: Entity<TextEditor>,
    second: Entity<TextEditor>,
}

#[derive(Default)]
pub(super) struct GithubUi {
    org: Option<String>,
    orgs: Vec<Org>,
    page: Option<Page>,
    form: Form,
    picked: Vec<Feature>,
    organization_owner: bool,
    busy: bool,
    note: Option<String>,
    asked: bool,
    polling: bool,
    editors: Option<Editors>,
}

fn act(id: &str, text: &str, kind: ButtonKind, enabled: bool, a: Appearance) -> Stateful<Div> {
    let state = if enabled {
        PartState::Rest
    } else {
        PartState::Disabled
    };
    button(SharedString::from(id.to_owned()), text, kind, state, a)
}

fn fetch(store: &Accounts, org: Option<String>) -> (Vec<Org>, Option<Page>, Option<String>) {
    let orgs = store
        .github_call(&github::list_orgs())
        .map(|v| github::orgs(&v))
        .unwrap_or_default();
    let org = org.unwrap_or_else(|| github::default_org(&orgs));
    match store.github_call(&github::get(&org)) {
        Ok(v) => (orgs, github::parse(&v), None),
        Err(e) => (orgs, None, Some(e)),
    }
}

impl AccountsView {
    pub fn show_github(&mut self, flow: Option<Flow>, cx: &mut Context<Self>) {
        self.tab = Tab::GitHub;
        if let Some(flow) = flow {
            self.github.org = Some(flow.org.clone());
            self.github.asked = true;
            self.github.picked = github::picked_from(flow.features.as_deref());
            let form = if flow.action == "link" {
                Form::Link
            } else {
                Form::Create
            };
            self.github_form(form, cx);
        }
        self.github_refresh(cx);
        cx.notify();
    }

    pub(super) fn github_refresh(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let org = self.github.org.clone();
        cx.spawn(async move |this, cx| {
            let got = cx
                .background_executor()
                .spawn(async move { fetch(&store, org) })
                .await;
            this.update(cx, |view, cx| view.github_landed(got, cx)).ok();
        })
        .detach();
    }

    fn github_landed(
        &mut self,
        (orgs, page, error): (Vec<Org>, Option<Page>, Option<String>),
        cx: &mut Context<Self>,
    ) {
        self.github.orgs = orgs;
        if let Some(page) = &page {
            self.github.org = Some(page.org.clone());
            if page.bot.is_some() {
                self.github.asked = false;
            }
        }
        self.github.page = page;
        if error.is_some() {
            self.github.note = error;
        }
        cx.notify();
    }

    fn github_org(&self) -> String {
        self.github
            .org
            .clone()
            .unwrap_or_else(|| github::default_org(&self.github.orgs))
    }

    fn github_pick_org(&mut self, org: String, cx: &mut Context<Self>) {
        self.github.org = Some(org);
        self.github.form = Form::None;
        self.github.editors = None;
        self.github.note = None;
        self.github_refresh(cx);
    }

    fn github_form(&mut self, form: Form, cx: &mut Context<Self>) {
        let first_hint = match form {
            Form::Link => t::github::app_app_id(),
            Form::Paste => t::github::app_address(),
            _ => t::github::app_owner(),
        };
        let first = cx.new(|cx| TextEditor::new(first_hint, 1, cx).single_line());
        let second = cx.new(|cx| TextEditor::new(t::github::app_key_entry(), 1, cx).single_line());
        if form == Form::Create {
            let owner = self
                .github
                .orgs
                .iter()
                .find(|o| Some(&o.id) == self.github.org.as_ref())
                .and_then(|o| o.github_owner.clone())
                .unwrap_or_default();
            first.update(cx, |e, cx| e.set_text(&owner, cx));
            if self.github.picked.is_empty() {
                self.github.picked = github::picked_from(None);
            }
        }
        self.github.editors = Some(Editors { first, second });
        self.github.form = form;
        self.github.note = None;
        cx.notify();
    }

    fn github_close(&mut self, cx: &mut Context<Self>) {
        self.github.form = Form::None;
        self.github.editors = None;
        cx.notify();
    }

    fn github_toggle(&mut self, feature: Feature, cx: &mut Context<Self>) {
        let picked = &mut self.github.picked;
        if let Some(at) = picked.iter().position(|f| *f == feature) {
            picked.remove(at);
        } else {
            picked.push(feature);
        }
        cx.notify();
    }

    fn github_text(&self, cx: &Context<Self>) -> (String, String) {
        match &self.github.editors {
            Some(e) => (
                e.first.read(cx).text().to_owned(),
                e.second.read(cx).text().to_owned(),
            ),
            None => (String::new(), String::new()),
        }
    }

    fn github_submit(&mut self, cx: &mut Context<Self>) {
        let org = self.github_org();
        let (first, second) = self.github_text(cx);
        let (request, after) = match self.github.form {
            Form::Create => (
                github::create(
                    &org,
                    &first,
                    self.github.organization_owner,
                    &self.github.picked,
                ),
                After::Browser,
            ),
            Form::Link => (github::link(&org, &first, &second), After::Refresh),
            Form::Paste => (github::paste(&org, &first), After::Refresh),
            Form::Forget | Form::None => return,
        };
        self.github_send(request, after, cx);
    }

    fn github_forget(&mut self, keep_key: bool, cx: &mut Context<Self>) {
        let org = self.github_org();
        self.github_send(github::forget(&org, keep_key), After::Refresh, cx);
    }

    fn github_check(&mut self, cx: &mut Context<Self>) {
        let org = self.github_org();
        self.github_send(github::check(&org), After::Refresh, cx);
    }

    fn github_send(&mut self, request: Request, after: After, cx: &mut Context<Self>) {
        if self.github.busy {
            return;
        }
        self.github.busy = true;
        self.github.note = None;
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { store.github_call(&request) })
                .await;
            this.update(cx, |view, cx| view.github_sent(reply, after, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn github_sent(&mut self, reply: Result<Value, String>, after: After, cx: &mut Context<Self>) {
        self.github.busy = false;
        match reply {
            Ok(v) => {
                if after == After::Browser {
                    if let Some(url) = github::start_url(&v) {
                        cx.open_url(&url);
                    }
                    self.github.form = Form::None;
                    self.github.editors = None;
                    self.github_poll(cx);
                } else {
                    self.github.form = Form::None;
                    self.github.editors = None;
                }
            }
            Err(e) => self.github.note = Some(e),
        }
        self.github_refresh(cx);
        cx.notify();
    }

    fn github_poll(&mut self, cx: &mut Context<Self>) {
        if self.github.polling {
            return;
        }
        self.github.polling = true;
        let store: Arc<Accounts> = self.store.clone();
        cx.spawn(async move |this, cx| {
            for _ in 0..POLLS {
                cx.background_executor().timer(POLL).await;
                let org = this.update(cx, |v, _| v.github.org.clone()).ok().flatten();
                let s = store.clone();
                let got = cx
                    .background_executor()
                    .spawn(async move { fetch(&s, org) })
                    .await;
                let waiting = matches!(&got.1, Some(p) if p.pending == Some(Pending::Waiting));
                let shown = this
                    .update(cx, |view, cx| view.github_landed(got, cx))
                    .is_ok();
                if !waiting || !shown {
                    break;
                }
            }
            this.update(cx, |view, _| view.github.polling = false).ok();
        })
        .detach();
    }

    pub(super) fn github_page(&self, a: Appearance, cx: &mut Context<Self>) -> Stateful<Div> {
        let g = &self.github;
        let mut page = div()
            .id("accounts-github")
            .flex()
            .flex_col()
            .gap(px(SPACE[2]))
            .p(px(SIDE_PADDING))
            .child(label(
                t::github::app_heading(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::github::app_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
            .child(self.github_orgs(a, cx));
        if g.asked {
            page = page.child(label(
                t::github::app_asked(),
                TypeRole::Label,
                Ink::Needs,
                a,
            ));
        }
        if let Some(note) = &g.note {
            page = page.child(label(note, TypeRole::Label, Ink::Needs, a));
        }
        if g.busy {
            page = page.child(label(
                t::github::app_working(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        if let Some(p) = g.page.as_ref().and_then(|p| p.pending.as_ref()) {
            let ink = match p {
                Pending::Waiting => Ink::TextMuted,
                Pending::Done(_) => Ink::Text,
                _ => Ink::Needs,
            };
            page = page.child(label(&p.line(), TypeRole::Label, ink, a));
            if *p == Pending::Waiting && g.form == Form::None {
                page = page.child(
                    act(
                        "github-paste",
                        t::github::app_paste_address(),
                        ButtonKind::Ghost,
                        !g.busy,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.github_form(Form::Paste, cx))),
                );
            }
        }
        page = page.child(self.github_bot(a, cx));
        if g.form != Form::None {
            page = page.child(self.github_form_view(a, cx));
        }
        if let Some(p) = g.page.as_ref().filter(|p| p.bot.is_some()) {
            page = page.child(label(
                t::github::app_installations(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ));
            if p.installs.is_empty() {
                page = page.child(label(
                    t::github::app_no_installations(),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                ));
            }
            for (i, row) in p.installs.iter().enumerate() {
                page = page.child(self.github_install(i, row, a, cx));
            }
        }
        page
    }

    fn github_orgs(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let chosen = self.github_org();
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(SPACE[1]))
            .child(label(
                t::github::app_organization(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        for org in &self.github.orgs {
            let id = org.id.clone();
            let kind = if org.id == chosen {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            row = row.child(
                act(&format!("github-org-{}", org.id), &org.name, kind, true, a).on_click(
                    cx.listener(move |this, _, _, cx| this.github_pick_org(id.clone(), cx)),
                ),
            );
        }
        row
    }

    fn github_bot(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let g = &self.github;
        let idle = !g.busy && g.form == Form::None;
        let Some(bot) = g.page.as_ref().and_then(|p| p.bot.clone()) else {
            return card(a)
                .p(px(SPACE[2]))
                .flex()
                .flex_col()
                .gap(px(SPACE[1]))
                .child(label(
                    t::github::app_none(),
                    TypeRole::Label,
                    Ink::TextMuted,
                    a,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(SPACE[1]))
                        .child(
                            act(
                                "github-create",
                                t::github::app_create(),
                                ButtonKind::Primary,
                                idle,
                                a,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.github_form(Form::Create, cx)),
                            ),
                        )
                        .child(
                            act(
                                "github-link",
                                t::github::app_use_existing(),
                                ButtonKind::Secondary,
                                idle,
                                a,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.github_form(Form::Link, cx)),
                            ),
                        ),
                );
        };
        let words: Vec<String> = bot
            .features
            .iter()
            .map(|f| github::feature_word(f))
            .collect();
        let mut buttons = div().flex().flex_wrap().gap(px(SPACE[1]));
        if let Some(url) = bot.install_url.clone() {
            buttons = buttons.child(
                act(
                    "github-install",
                    t::github::app_install(),
                    ButtonKind::Primary,
                    true,
                    a,
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        buttons = buttons
            .child(
                act(
                    "github-check",
                    t::github::app_check(),
                    ButtonKind::Secondary,
                    idle,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| this.github_check(cx))),
            )
            .child(
                act(
                    "github-forget",
                    t::github::app_forget(),
                    ButtonKind::Ghost,
                    idle,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.github.form = Form::Forget;
                    cx.notify();
                })),
            );
        card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(SPACE[1]))
            .child(label(&bot.title(), TypeRole::Heading, Ink::Text, a))
            .child(label(&bot.subtitle(), TypeRole::Meta, Ink::TextMuted, a))
            .children((!words.is_empty()).then(|| {
                label(
                    &format!("{}: {}", t::github::app_features(), words.join(", ")),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                )
            }))
            .child(buttons)
    }

    fn github_install(
        &self,
        i: usize,
        row: &github::Install,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = if row.missing.is_empty() && !row.suspended {
            Ink::TextMuted
        } else {
            Ink::Needs
        };
        let mut body = card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(SPACE[1]))
            .child(label(&row.account, TypeRole::Label, Ink::Text, a))
            .child(label(&row.line(), TypeRole::Meta, ink, a));
        for line in row.gap_lines() {
            body = body.child(label(&line, TypeRole::Meta, Ink::TextFaint, a));
        }
        if let Some(url) = row.missing.iter().find_map(|g| g.grant_url.clone()) {
            body = body.child(
                act(
                    &format!("github-grant-{i}"),
                    t::github::app_grant(),
                    ButtonKind::Secondary,
                    true,
                    a,
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        body
    }

    fn github_form_view(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let g = &self.github;
        let cancel = act(
            "github-cancel",
            t::github::app_cancel(),
            ButtonKind::Ghost,
            !g.busy,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.github_close(cx)));
        let mut form = card(a).p(px(SPACE[2])).flex().flex_col().gap(px(SPACE[1]));
        if g.form == Form::Forget {
            return form
                .child(label(
                    t::github::app_forget_ask(),
                    TypeRole::Label,
                    Ink::Text,
                    a,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(SPACE[1]))
                        .child(
                            act(
                                "github-forget-keep",
                                t::github::app_forget_keep(),
                                ButtonKind::Primary,
                                !g.busy,
                                a,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.github_forget(true, cx))),
                        )
                        .child(
                            act(
                                "github-forget-remove",
                                t::github::app_forget_remove(),
                                ButtonKind::Secondary,
                                !g.busy,
                                a,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.github_forget(false, cx))),
                        )
                        .child(cancel),
                );
        }
        let Some(editors) = &g.editors else {
            return form;
        };
        let (title, go) = match g.form {
            Form::Link => (t::github::app_use_existing(), t::github::app_link()),
            Form::Paste => (
                t::github::app_paste_address(),
                t::github::app_paste_address(),
            ),
            _ => (t::github::app_create(), t::github::app_continue_browser()),
        };
        form = form
            .child(label(title, TypeRole::Label, Ink::Text, a))
            .child(self.github_field(&editors.first, a));
        if g.form == Form::Link {
            form = form.child(self.github_field(&editors.second, a));
        }
        if g.form == Form::Create {
            let org_owner = g.organization_owner;
            form = form.child(
                div()
                    .flex()
                    .gap(px(SPACE[1]))
                    .child(
                        act(
                            "github-owner-user",
                            t::github::app_owner_user(),
                            if org_owner {
                                ButtonKind::Secondary
                            } else {
                                ButtonKind::Primary
                            },
                            true,
                            a,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.github.organization_owner = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        act(
                            "github-owner-org",
                            t::github::app_owner_org(),
                            if org_owner {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                            true,
                            a,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.github.organization_owner = true;
                            cx.notify();
                        })),
                    ),
            );
            let mut features = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SPACE[1]))
                .child(label(
                    t::github::app_features(),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                ));
            for feature in CHOICES {
                let on = g.picked.contains(&feature);
                features = features.child(
                    act(
                        &format!("github-feature-{}", feature.id()),
                        &github::feature_word(feature.id()),
                        if on {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Secondary
                        },
                        true,
                        a,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.github_toggle(feature, cx))),
                );
            }
            form = form.child(features);
        }
        form.child(
            div()
                .flex()
                .gap(px(SPACE[1]))
                .child(
                    act("github-go", go, ButtonKind::Primary, !g.busy, a)
                        .on_click(cx.listener(|this, _, _, cx| this.github_submit(cx))),
                )
                .child(cancel),
        )
    }

    fn github_field(&self, editor: &Entity<TextEditor>, a: Appearance) -> Div {
        div()
            .h(px(30.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(notchling_kit::metric::RADIUS_SM))
            .fill(Ink::Card, a)
            .border(px(1.0))
            .border_color(notchling_kit::ui::hsla(Ink::Hairline.color(a)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .kit_type(TypeRole::Body)
                    .ink(Ink::Text, a)
                    .child(editor.clone()),
            )
    }
}
