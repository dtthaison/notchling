use std::collections::HashMap;
use std::path::Path;

use notchling_engine::store;
use serde_json::{json, Value};

const OLD_FILE: &str = "chat-drafts.json";
const EDIT: &str = "\u{1f}edit";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptEdit {
    pub outbox_id: String,
    pub session: String,
    pub was: String,
    pub text: String,
    pub unheard: Option<String>,
}

impl KeptEdit {
    pub fn changed(&self) -> bool {
        let typed = self.text.trim();
        !typed.is_empty() && typed != self.was.trim()
    }

    pub fn saved(&self) -> String {
        json!({
            "id": self.outbox_id, "session": self.session, "was": self.was, "text": self.text,
            "unheard": self.unheard,
        })
        .to_string()
    }

    fn read(saved: &str) -> Option<KeptEdit> {
        let value: Value = serde_json::from_str(saved).ok()?;
        let field = |key: &str| value.get(key)?.as_str().map(str::to_owned);
        Some(KeptEdit {
            outbox_id: field("id")?,
            session: field("session")?,
            was: field("was")?,
            text: field("text")?,
            unheard: field("unheard"),
        })
    }
}

pub fn edit_key(row_id: &str) -> String {
    format!("{row_id}{EDIT}")
}

pub fn split(
    saved: &HashMap<String, String>,
) -> (HashMap<String, String>, HashMap<String, KeptEdit>) {
    let mut drafts = HashMap::new();
    let mut edits = HashMap::new();
    for (key, text) in saved {
        match key.strip_suffix(EDIT) {
            Some(row) => edits.extend(KeptEdit::read(text).map(|kept| (row.to_owned(), kept))),
            None => {
                drafts.insert(key.clone(), text.clone());
            }
        }
    }
    (drafts, edits)
}

pub fn load(data_dir: &Path) -> HashMap<String, String> {
    import_old(data_dir);
    store::drafts(data_dir).unwrap_or_default()
}

pub fn put(data_dir: &Path, row_id: &str, text: &str) -> Result<(), String> {
    store::put_draft(data_dir, row_id, text, now_ms())
}

pub fn put_all(data_dir: &Path, entries: &[(String, String)]) -> Result<(), String> {
    let entries: Vec<(&str, &str)> = entries
        .iter()
        .map(|(key, text)| (key.as_str(), text.as_str()))
        .collect();
    store::put_drafts(data_dir, &entries, now_ms())
}

fn import_old(data_dir: &Path) {
    let old = data_dir.join(OLD_FILE);
    let Ok(bytes) = std::fs::read(&old) else {
        return;
    };
    let Ok(drafts) = serde_json::from_slice::<HashMap<String, String>>(&bytes) else {
        return;
    };
    let moved = drafts
        .iter()
        .filter(|(_, text)| !text.is_empty())
        .all(|(id, text)| put(data_dir, id, text).is_ok());
    if moved {
        let _ = std::fs::remove_file(old);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_come_back_after_a_restart() {
        let dir = crate::testutil::Scratch::new("drafts");
        put(dir.path(), "job-1", "half a reply\nsecond line").unwrap();
        put(dir.path(), "codex:s1", "fix the build").unwrap();
        assert_eq!(
            load(dir.path()),
            HashMap::from([
                ("job-1".to_owned(), "half a reply\nsecond line".to_owned()),
                ("codex:s1".to_owned(), "fix the build".to_owned()),
            ])
        );
        put(dir.path(), "job-1", "").unwrap();
        assert_eq!(load(dir.path()).len(), 1);
    }

    #[test]
    fn an_open_edit_is_kept_apart_from_the_chats_own_draft() {
        let dir = crate::testutil::Scratch::new("drafts-edit");
        let kept = KeptEdit {
            outbox_id: "o1".into(),
            session: "codex:s1".into(),
            was: "queued".into(),
            text: "queued, changed\n\"quoted\"".into(),
            unheard: Some("queued, sent".into()),
        };
        put_all(
            dir.path(),
            &[
                ("job-1".to_owned(), "earlier".to_owned()),
                (edit_key("job-1"), kept.saved()),
                (edit_key("job-2"), "{broken".to_owned()),
            ],
        )
        .unwrap();
        let (drafts, edits) = split(&load(dir.path()));
        assert_eq!(drafts, HashMap::from([("job-1".into(), "earlier".into())]));
        assert_eq!(edits, HashMap::from([("job-1".into(), kept.clone())]));
        assert!(kept.changed());
        for text in ["", "  ", "queued", "queued\n"] {
            let same = KeptEdit {
                text: text.into(),
                ..kept.clone()
            };
            assert!(!same.changed(), "{text:?}");
        }
        put_all(dir.path(), &[(edit_key("job-1"), String::new())]).unwrap();
        assert!(split(&load(dir.path())).1.is_empty());
    }

    #[test]
    fn the_old_json_file_is_moved_in_once() {
        let dir = crate::testutil::Scratch::new("drafts-old");
        dir.write(OLD_FILE, r#"{"a":"","b":"kept"}"#);
        assert_eq!(
            load(dir.path()),
            HashMap::from([("b".into(), "kept".into())])
        );
        assert!(!dir.path().join(OLD_FILE).exists());
        dir.write(OLD_FILE, "{not json");
        assert_eq!(load(dir.path()).len(), 1);
        assert!(
            dir.path().join(OLD_FILE).exists(),
            "a broken file is left alone"
        );
    }
}
