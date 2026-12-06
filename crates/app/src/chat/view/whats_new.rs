use gpui::{AppContext, Context};
use notchling_engine::settings::Settings;
use notchling_engine::whatsnew;
use serde_json::json;

use super::ChatView;
use crate::sheets::whats_new::Model;
use crate::sheets::whats_new_view::WhatsNewView;

const VERSION: &str = env!("CARGO_PKG_VERSION");

impl ChatView {
    pub(super) fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        let model = Model::new(whatsnew::builtin(), VERSION);
        let entity = cx.new(|_| WhatsNewView::new(model));
        self.show_sheet(entity, cx);
        self.record_whats_new_seen();
    }

    pub(super) fn open_whats_new_once(&mut self, cx: &mut Context<Self>) {
        if self.root.fixture.is_some() {
            return;
        }
        let Ok(store) = Settings::open(&self.root.data_dir.join("settings.json")) else {
            return;
        };
        let enabled = store.get_bool("showWhatsNew").unwrap_or(true);
        let seen = store.get_str("whatsNewSeen");
        if whatsnew::due(VERSION, seen.as_deref(), enabled) {
            self.open_whats_new(cx);
        }
    }

    fn record_whats_new_seen(&self) {
        if self.root.fixture.is_some() {
            return;
        }
        let Ok(mut store) = Settings::open(&self.root.data_dir.join("settings.json")) else {
            return;
        };
        let _ = store.set("whatsNewSeen", json!(VERSION));
    }
}
