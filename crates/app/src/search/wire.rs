use notchling_engine::contract::Tool;
use notchling_engine::search::facets::FacetValue;
use notchling_engine::search::query::filter::Filter;
use notchling_engine::search::{artifact_id_in, PageEntry, SessionTool};
use notchling_local_api::ops;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub op: &'static str,
    pub args: Value,
}

impl Call {
    pub fn query(text: &str, limit: usize, corpora: &[&str]) -> Call {
        Call {
            op: ops::SEARCH_QUERY,
            args: json!({ "text": text, "limit": limit, "corpora": corpora }),
        }
    }

    pub fn hybrid(mut self) -> Call {
        if let Some(args) = self.args.as_object_mut() {
            args.insert("mode".to_owned(), json!("hybrid"));
        }
        self
    }

    pub fn settings_by_meaning(text: &str, limit: usize) -> Call {
        Call {
            op: ops::SEARCH_QUERY,
            args: json!({
                "text": text,
                "limit": limit,
                "corpora": ["settings"],
                "mode": "semantic",
            }),
        }
    }

    pub fn embed_settings(docs: &[(String, String)]) -> Call {
        let docs: Vec<Value> = docs
            .iter()
            .map(|(id, text)| json!({ "id": id, "text": text }))
            .collect();
        Call {
            op: ops::EMBED_SETTINGS,
            args: json!({ "docs": docs }),
        }
    }

    pub fn embed_refresh() -> Call {
        Call {
            op: ops::EMBED_REFRESH,
            args: json!({}),
        }
    }

    pub fn embed_model(op: &'static str, model: &str) -> Call {
        Call {
            op,
            args: json!({ "model": model }),
        }
    }

    pub fn filtered(text: &str, limit: usize, corpora: &[&str], filter: &Filter) -> Call {
        let mut call = Call::query(text, limit, corpora);
        if !filter.is_empty() {
            if let (Some(args), Ok(value)) =
                (call.args.as_object_mut(), serde_json::to_value(filter))
            {
                args.insert("filter".to_owned(), value);
            }
        }
        call
    }

    pub fn facets(corpus: &str, name: &str, prefix: &str, limit: usize) -> Call {
        let mut args = json!({ "corpus": corpus, "name": name, "limit": limit });
        if !prefix.is_empty() {
            args["prefix"] = json!(prefix);
        }
        Call {
            op: ops::SEARCH_FACETS,
            args,
        }
    }

    pub fn pages_list() -> Call {
        Call {
            op: ops::PAGES_LIST,
            args: json!({}),
        }
    }

    pub fn pages_find(query: &str) -> Call {
        Call {
            op: ops::PAGES_FIND,
            args: json!({ "query": query }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub file: String,
    pub project: String,
    pub account: String,
    pub updated_secs: f64,
    pub link: String,
    pub path: String,
    pub version: String,
    pub related: bool,
}

impl Page {
    pub fn key(&self) -> &str {
        if self.folder.is_empty() {
            &self.id
        } else {
            &self.folder
        }
    }

    pub fn entry(&self) -> PageEntry {
        PageEntry {
            folder: self.folder.clone(),
            file: self.file.clone(),
            title: self.title.clone(),
            url: self.link.clone(),
            source: String::new(),
            cwd: String::new(),
            project: self.project.clone(),
            account: self.account.clone(),
            updated: self.updated_secs,
            version: self.version.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub id: String,
    pub tool: SessionTool,
    pub session_id: String,
    pub title: String,
    pub folder: String,
    pub snippet: Option<String>,
    pub highlights: Vec<(usize, usize)>,
    pub updated_secs: f64,
    pub parent: Option<String>,
    pub related: bool,
}

impl SessionRow {
    pub fn child(&self) -> Option<String> {
        self.parent.as_ref().map(|_| self.id.clone())
    }

    pub fn reference(&self) -> SessionRef {
        self.parent
            .as_deref()
            .and_then(SessionRef::parse)
            .unwrap_or_else(|| SessionRef {
                tool: self.tool,
                session_id: self.session_id.clone(),
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRef {
    pub tool: SessionTool,
    pub session_id: String,
}

impl SessionRef {
    pub fn parse(key: &str) -> Option<SessionRef> {
        let named = key
            .split_once(':')
            .and_then(|(prefix, id)| Some((Tool::parse(prefix)?, id)));
        let (tool, id) = match named {
            Some(named) => named,
            None => (Tool::of_session(key)?, key),
        };
        (!id.is_empty()).then(|| SessionRef {
            tool: SessionTool::of(tool),
            session_id: id.to_owned(),
        })
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.tool.key(), self.session_id)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub pages: Vec<Page>,
    pub sessions: Vec<SessionRow>,
    pub secrets: Vec<notchling_engine::vault::VaultEntry>,
    pub indexing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageList {
    pub pages: Vec<Page>,
    pub truncated: bool,
}

fn field<'a>(v: &'a Value, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .find_map(|n| v.get(*n))
        .filter(|v| !v.is_null())
}

fn text(v: &Value, names: &[&str]) -> Option<String> {
    field(v, names)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.is_empty())
}

fn flag(v: &Value, name: &str) -> bool {
    field(v, &[name]).and_then(Value::as_bool).unwrap_or(false)
}

fn related(v: &Value) -> bool {
    text(v, &["match"]).as_deref() == Some("semantic")
}

fn secs(v: &Value, names: &[&str]) -> f64 {
    let n = field(v, names).and_then(Value::as_f64).unwrap_or(0.0);
    if n >= 100_000_000_000.0 {
        n / 1000.0
    } else {
        n
    }
}

fn list<'a>(v: &'a Value, name: &str) -> &'a [Value] {
    field(v, &[name])
        .or(Some(v))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn last_component(path: &str) -> Option<String> {
    path.rsplit('/').find(|p| !p.is_empty()).map(str::to_owned)
}

fn pairs(v: Option<&Value>) -> Vec<(usize, usize)> {
    v.and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let (start, end) = match item {
                        Value::Array(pair) if pair.len() == 2 => {
                            (pair[0].as_u64(), pair[1].as_u64())
                        }
                        Value::Object(_) => (
                            field(item, &["start"]).and_then(Value::as_u64),
                            field(item, &["end"]).and_then(Value::as_u64),
                        ),
                        _ => (None, None),
                    };
                    Some((usize::try_from(start?).ok()?, usize::try_from(end?).ok()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_results(v: &Value) -> Results {
    Results {
        pages: list(v, "pages").iter().filter_map(parse_page).collect(),
        sessions: list(v, "sessions")
            .iter()
            .filter_map(parse_session)
            .collect(),
        indexing: flag(v, "indexing"),
        secrets: Vec::new(),
    }
}

pub fn parse_settings_by_meaning(v: &Value) -> Vec<(String, f64)> {
    list(v, "settings")
        .iter()
        .filter_map(|item| {
            let id = text(item, &["id"])?;
            Some((id, field(item, &["score"]).and_then(Value::as_f64)?))
        })
        .collect()
}

pub fn parse_facets(v: &Value) -> Vec<FacetValue> {
    list(v, "values")
        .iter()
        .filter_map(|item| {
            let value = text(item, &["value"])?;
            Some(FacetValue {
                label: text(item, &["label"]).unwrap_or_else(|| value.clone()),
                count: field(item, &["count"])
                    .and_then(Value::as_u64)
                    .map_or(0, |n| n as usize),
                value,
            })
        })
        .collect()
}

pub fn facets_whole(v: &Value) -> bool {
    list(v, "disabled").is_empty()
}

pub fn parse_pages(v: &Value) -> PageList {
    PageList {
        pages: list(v, "pages").iter().filter_map(parse_page).collect(),
        truncated: flag(v, "truncated"),
    }
}

pub fn parse_page(v: &Value) -> Option<Page> {
    if !v.is_object() {
        return None;
    }
    let link = text(v, &["url", "link"]).unwrap_or_default();
    let id = text(v, &["id", "artifactId"])
        .or_else(|| artifact_id_in(&link))
        .unwrap_or_default();
    let folder = text(v, &["folder"]).unwrap_or_default();
    let path = text(v, &["path"]).unwrap_or_default();
    if id.is_empty() && folder.is_empty() && path.is_empty() {
        return None;
    }
    let title = text(v, &["title"])
        .or_else(|| last_component(&folder))
        .unwrap_or_else(|| id.clone());
    Some(Page {
        id,
        title,
        folder,
        file: text(v, &["file"]).unwrap_or_default(),
        project: text(v, &["project"]).unwrap_or_default(),
        account: text(v, &["account"]).unwrap_or_default(),
        updated_secs: secs(v, &["updated", "modified"]),
        link,
        path,
        version: text(v, &["version"]).unwrap_or_default(),
        related: related(v),
    })
}

pub fn parse_session(v: &Value) -> Option<SessionRow> {
    let id = text(v, &["key", "id"])?;
    let from_key = SessionRef::parse(&id);
    let tool = match text(v, &["tool", "toolKey"]) {
        Some(key) => SessionTool::from_key(&key)?,
        None => from_key.as_ref()?.tool,
    };
    let session_id = text(v, &["session_id", "sessionId", "sessionID"])
        .or_else(|| from_key.map(|r| r.session_id))
        .unwrap_or_else(|| id.clone());
    let folder = text(v, &["folder", "cwd"]).unwrap_or_default();
    let title = text(v, &["title"])
        .or_else(|| last_component(&folder))
        .unwrap_or_else(|| id.clone());
    Some(SessionRow {
        id,
        tool,
        session_id,
        title,
        folder,
        snippet: text(v, &["snippet"]),
        highlights: pairs(field(v, &["highlights"])),
        updated_secs: secs(v, &["modified", "updated"]),
        parent: text(v, &["parent"]),
        related: related(v),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_carry_the_contracts_arguments() {
        assert_eq!(
            Call::query("bridge", 30, &["sessions", "pages"]),
            Call {
                op: "search.query",
                args: json!({"text": "bridge", "limit": 30, "corpora": ["sessions", "pages"]})
            }
        );
        assert_eq!(Call::pages_list().op, "pages.list");
        assert_eq!(Call::pages_list().args, json!({}));
        assert_eq!(Call::pages_find("x").op, "pages.find");
        assert_eq!(
            Call::pages_find("KVBHDXYvY8f1b1AZG6PbAR").args,
            json!({"query": "KVBHDXYvY8f1b1AZG6PbAR"})
        );
    }

    #[test]
    fn an_empty_filter_leaves_the_call_as_it_was() {
        let none = Call::filtered("bridge", 30, &["sessions"], &Filter::default());
        assert_eq!(none, Call::query("bridge", 30, &["sessions"]));
        let filter = Filter {
            tool: Some(vec!["codex".into()]),
            after: Some(10.0),
            ..Filter::default()
        };
        assert_eq!(
            Call::filtered("", 30, &["sessions"], &filter).args,
            json!({"text": "", "limit": 30, "corpora": ["sessions"],
                   "filter": {"tool": ["codex"], "after": 10.0}})
        );
    }

    #[test]
    fn the_facet_call_and_its_answer() {
        assert_eq!(
            Call::facets("sessions", "tool", "", 100),
            Call {
                op: "search.facets",
                args: json!({"corpus": "sessions", "name": "tool", "limit": 100})
            }
        );
        assert_eq!(Call::facets("pages", "owner", "b", 5).args["prefix"], "b");
        let values = parse_facets(&json!({"values": [
            {"value": "/w/a", "label": "a", "count": 3},
            {"value": "claude"},
            {"label": "no value"}
        ], "disabled": [], "dropped": []}));
        assert_eq!(values.len(), 2);
        assert_eq!(values[0].label, "a");
        assert_eq!(values[0].count, 3);
        assert_eq!(values[1].label, "claude");
        assert!(parse_facets(&json!({})).is_empty());
    }

    #[test]
    fn a_full_answer_is_read_as_the_daemon_sends_it() {
        let v = json!({
            "pages": [{
                "id": "KVBHDXYvY8f1b1AZG6PbAR", "title": "Bridge plan", "url": "https://claude.ai/artifact/KVBHDXYvY8f1b1AZG6PbAR",
                "project": "notchling", "account": "me@example.com", "updated": 1_800_000_000.5, "version": "1793506664-65e3",
                "folder": "bridge-plan-1a2b3c4d", "file": "index.html", "source": "/w/plan.html",
                "path": "/Users/me/Library/Application Support/Notchling/pages/bridge-plan-1a2b3c4d/index.html",
                "extra": true
            }],
            "sessions": [{
                "key": "codex:0199a1b2", "tool": "codex", "session_id": "0199a1b2", "title": "Fix the bridge",
                "folder": "/work/nl", "path": "/codex/sessions/rollout.jsonl", "config_dir": null,
                "modified": 1_800_000_100, "snippet": "the bridge was off", "highlights": [[4, 10]], "score": 61.5
            }],
            "indexing": true
        });
        let r = parse_results(&v);
        assert!(r.indexing);
        assert_eq!(r.pages.len(), 1);
        let p = &r.pages[0];
        assert_eq!(p.id, "KVBHDXYvY8f1b1AZG6PbAR");
        assert_eq!(p.title, "Bridge plan");
        assert_eq!(p.folder, "bridge-plan-1a2b3c4d");
        assert_eq!(p.file, "index.html");
        assert_eq!(p.project, "notchling");
        assert_eq!(p.account, "me@example.com");
        assert_eq!(p.updated_secs, 1_800_000_000.5);
        assert_eq!(p.link, "https://claude.ai/artifact/KVBHDXYvY8f1b1AZG6PbAR");
        assert_eq!(p.version, "1793506664-65e3");
        assert!(p.path.ends_with("/pages/bridge-plan-1a2b3c4d/index.html"));
        assert_eq!(p.key(), "bridge-plan-1a2b3c4d");
        let s = &r.sessions[0];
        assert_eq!(s.id, "codex:0199a1b2");
        assert_eq!(s.tool, SessionTool::Codex);
        assert_eq!(s.session_id, "0199a1b2");
        assert_eq!(s.title, "Fix the bridge");
        assert_eq!(s.folder, "/work/nl");
        assert_eq!(s.snippet.as_deref(), Some("the bridge was off"));
        assert_eq!(s.highlights, vec![(4, 10)]);
        assert_eq!(s.updated_secs, 1_800_000_100.0);
        assert_eq!(
            s.reference(),
            SessionRef {
                tool: SessionTool::Codex,
                session_id: "0199a1b2".into()
            }
        );
    }

    #[test]
    fn nulls_the_swift_spellings_and_milliseconds_are_read_too() {
        let v = json!({
            "pages": [{
                "id": null, "folder": "one-9f3e", "file": "index.html", "path": null,
                "link": "https://claude.ai/code/artifact/abcdefghijklmnopqrst",
                "project": "notchling", "updated": 1_800_000_000_000i64
            }],
            "sessions": [{
                "id": "claude:7c1e", "toolKey": "claude", "sessionID": "7c1e", "cwd": "/work/nl/app",
                "updated": 1_800_000_000_000i64, "snippet": null, "highlights": [{"start": 1, "end": 3}]
            }]
        });
        let r = parse_results(&v);
        assert!(!r.indexing);
        let p = &r.pages[0];
        assert_eq!(p.id, "abcdefghijklmnopqrst", "no id: the link's");
        assert_eq!(p.title, "one-9f3e", "no title: the folder's name");
        assert_eq!(p.path, "", "null: no copy to load");
        assert_eq!(p.file, "index.html");
        assert_eq!(
            p.link,
            "https://claude.ai/code/artifact/abcdefghijklmnopqrst"
        );
        assert_eq!(p.project, "notchling");
        assert_eq!(p.updated_secs, 1_800_000_000.0);
        let s = &r.sessions[0];
        assert_eq!(s.tool, SessionTool::Claude);
        assert_eq!(s.session_id, "7c1e");
        assert_eq!(s.folder, "/work/nl/app");
        assert_eq!(s.title, "app", "no title: the folder's name");
        assert_eq!(s.snippet, None);
        assert_eq!(s.highlights, vec![(1, 3)]);
        assert_eq!(s.updated_secs, 1_800_000_000.0);
    }

    #[test]
    fn missing_lists_and_unreadable_rows_are_skipped() {
        assert_eq!(parse_results(&json!({})), Results::default());
        assert_eq!(parse_results(&json!("nope")), Results::default());
        let v = json!({
            "pages": [{"title": "no identity"}, 7, {"id": "idonly12345678901234"}],
            "sessions": [{"title": "no key"}, {"key": ""}, {"key": "agy:9"}]
        });
        let r = parse_results(&v);
        assert_eq!(r.pages.len(), 1);
        assert_eq!(r.pages[0].key(), "idonly12345678901234");
        assert_eq!(r.pages[0].title, "idonly12345678901234");
        assert_eq!(r.sessions.len(), 1);
        assert_eq!(r.sessions[0].tool, SessionTool::Antigravity);
        assert_eq!(r.sessions[0].session_id, "9");
        assert_eq!(r.sessions[0].title, "agy:9", "nothing else to call it");
        let s = parse_session(
            &json!({"key": "claude:1", "snippet": "", "highlights": [[2], [0, 2], "x", [-1, 2]]}),
        )
        .unwrap();
        assert_eq!(s.snippet, None);
        assert_eq!(s.highlights, vec![(0, 2)]);
    }

    #[test]
    fn a_session_of_an_unknown_tool_is_left_out_and_one_without_a_tool_stays() {
        let r = parse_results(&json!({"sessions": [
            {"key": "gemini:9", "tool": "gemini"},
            {"key": "gemini:10"},
            {"key": "9", "toolKey": "gemini"},
            {"key": "8"},
            {"key": "7", "tool": ""}
        ]}));
        let got: Vec<(&str, SessionTool)> =
            r.sessions.iter().map(|s| (s.id.as_str(), s.tool)).collect();
        assert_eq!(
            got,
            [("8", SessionTool::Claude), ("7", SessionTool::Claude)]
        );
    }

    #[test]
    fn a_page_list_says_when_it_was_cut_short() {
        let list = parse_pages(
            &json!({"pages": [{"id": "a", "folder": "a-1"}, {"folder": "b-2"}], "truncated": true}),
        );
        assert_eq!(list.pages.len(), 2);
        assert!(list.truncated);
        assert_eq!(list.pages[1].id, "");
        assert_eq!(list.pages[1].key(), "b-2");
        let none = parse_pages(&json!({"pages": "x"}));
        assert!(none.pages.is_empty() && !none.truncated);
        assert_eq!(parse_pages(&json!([{"folder": "c-3"}])).pages.len(), 1);
    }

    #[test]
    fn a_session_ref_round_trips_through_the_index_key() {
        let r = SessionRef::parse("codex:0199a1b2").unwrap();
        assert_eq!(r.tool, SessionTool::Codex);
        assert_eq!(r.session_id, "0199a1b2");
        assert_eq!(r.key(), "codex:0199a1b2");
        let bare = SessionRef::parse("7c1e-uuid").unwrap();
        assert_eq!(bare.tool, SessionTool::Claude);
        assert_eq!(bare.session_id, "7c1e-uuid");
        let starting = SessionRef::parse("claude-new:1").unwrap();
        assert_eq!(
            (starting.tool, starting.session_id.as_str()),
            (SessionTool::Claude, "claude-new:1")
        );
        let other = SessionRef::parse("codex-new:1").unwrap();
        assert_eq!(other.tool, SessionTool::Codex);
        let long = SessionRef::parse("antigravity:9f").unwrap();
        assert_eq!(long.key(), "agy:9f");
        assert_eq!(SessionRef::parse("other:x"), None);
        assert_eq!(SessionRef::parse(""), None);
        assert_eq!(SessionRef::parse("codex:"), None);
    }

    #[test]
    fn a_page_becomes_the_engines_entry() {
        let p = parse_page(
            &json!({"id": "abcdefghijklmnopqrst", "title": "T", "folder": "f-1", "file": "i.html",
            "path": "/pages/f-1/i.html", "url": "https://claude.ai/artifact/abcdefghijklmnopqrst",
            "account": "a", "project": "p", "updated": 5, "version": "v1"}),
        )
        .unwrap();
        let e = p.entry();
        assert_eq!(
            (e.folder.as_str(), e.file.as_str(), e.title.as_str()),
            ("f-1", "i.html", "T")
        );
        assert_eq!(e.url, p.link);
        assert_eq!(
            (
                e.account.as_str(),
                e.project.as_str(),
                e.updated,
                e.version.as_str()
            ),
            ("a", "p", 5.0, "v1")
        );
        assert_eq!(e.artifact_id(), Some("abcdefghijklmnopqrst"));
    }
}
