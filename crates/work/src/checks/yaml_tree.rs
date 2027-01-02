use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(super) const MAX_DEPTH: usize = 64;
pub(super) const MAX_WEIGHT: usize = 50_000;
pub(super) const TEXT_PER_NODE: usize = 16;
const MERGE: &str = "<<";
const NOTHING: &[&str] = &["~", "null", "Null", "NULL"];

pub(super) enum Kind {
    Text(String),
    List(Vec<Rc<Node>>),
    Map(Vec<Entry>),
    Unknown(Vec<String>),
}

#[derive(Clone)]
pub(super) struct Entry {
    pub key: String,
    pub line: usize,
    pub value: Rc<Node>,
}

pub(super) struct Node {
    pub line: usize,
    pub kind: Kind,
    weight: usize,
    depth: usize,
}

fn sum<'n>(nodes: impl Iterator<Item = &'n Rc<Node>>) -> (usize, usize) {
    nodes.fold((0, 0), |(weight, depth), node| {
        (weight + node.weight, depth.max(node.depth))
    })
}

impl Node {
    fn new(line: usize, kind: Kind) -> Node {
        let (weight, depth) = match &kind {
            Kind::Text(text) => (text.len() / TEXT_PER_NODE, 0),
            Kind::List(items) => sum(items.iter()),
            Kind::Map(entries) => sum(entries.iter().map(|entry| &entry.value)),
            Kind::Unknown(path) => (path.len(), 0),
        };
        Node {
            line,
            kind,
            weight: weight + 1,
            depth: depth + 1,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn texts(&self) -> Vec<&str> {
        match &self.kind {
            Kind::List(items) => items.iter().flat_map(|item| item.texts()).collect(),
            _ => self.text().into_iter().collect(),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        match &self.kind {
            Kind::Map(entries) => entries,
            _ => &[],
        }
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries().iter().find(|entry| entry.key == key)
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.entry(key).map(|entry| &*entry.value)
    }

    pub fn find<T>(&self, key: &str, of: &dyn Fn(&Entry) -> Option<T>) -> Option<T> {
        let own = self.entry(key).and_then(of);
        own.or_else(|| match &self.kind {
            Kind::List(items) => items.iter().find_map(|item| item.find(key, of)),
            _ => self.entries().iter().find_map(|e| e.value.find(key, of)),
        })
    }
}

fn map(items: &[Rc<Node>], spent: &mut usize) -> Option<Kind> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut merged = Vec::new();
    for [name, value] in items.as_chunks::<2>().0 {
        let (key, value) = (name.text().unwrap_or_default(), value.clone());
        match &value.kind {
            Kind::List(items) if key == MERGE => merged.extend(items.iter().cloned()),
            _ if key == MERGE => merged.push(value),
            _ if !seen.insert(key.to_string()) => return None,
            _ => entries.push(Entry {
                key: key.to_string(),
                line: name.line,
                value,
            }),
        }
    }
    for from in merged {
        let Kind::Map(more) = &from.kind else {
            return None;
        };
        *spent += more.len() + 1;
        if *spent > MAX_WEIGHT {
            return None;
        }
        let new = more.iter().filter(|entry| seen.insert(entry.key.clone()));
        entries.extend(new.cloned());
    }
    Some(Kind::Map(entries))
}

fn known(tag: Option<Cow<'_, Tag>>) -> bool {
    tag.is_none_or(|tag| tag.is_yaml_core_schema())
}

pub(super) fn parse(text: &str) -> Option<Vec<Rc<Node>>> {
    let mut docs = Vec::new();
    let mut named: BTreeMap<usize, Rc<Node>> = BTreeMap::new();
    let mut open: Vec<(usize, usize, bool, Vec<Rc<Node>>)> = Vec::new();
    let mut spent = 0;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.ok()?;
        let line = span.start.line().saturating_sub(1);
        let ends_map = matches!(event, Event::MappingEnd);
        let (anchor, node) = match event {
            Event::SequenceStart(anchor, tag) | Event::MappingStart(anchor, tag) => {
                open.push((line, anchor, known(tag), Vec::new()));
                if open.len() > MAX_DEPTH {
                    return None;
                }
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let (line, anchor, known, items) = open.pop()?;
                let kind = match known {
                    true if ends_map => map(&items, &mut spent)?,
                    true => Kind::List(items),
                    false => {
                        let path = items.iter().map(|i| i.text().map(str::to_string));
                        Kind::Unknown(path.collect::<Option<_>>().unwrap_or_default())
                    }
                };
                (anchor, Rc::new(Node::new(line, kind)))
            }
            Event::Scalar(value, style, anchor, tag) => {
                let nothing = style == ScalarStyle::Plain && NOTHING.contains(&&*value);
                let kind = match known(tag) {
                    true if nothing => Kind::Text(String::new()),
                    true => Kind::Text(value.into_owned()),
                    false => Kind::Unknown(Vec::new()),
                };
                let line = line + usize::from(style == ScalarStyle::Literal);
                (anchor, Rc::new(Node::new(line, kind)))
            }
            Event::Alias(anchor) => (0, named.get(&anchor)?.clone()),
            _ => continue,
        };
        if node.weight > MAX_WEIGHT || node.depth > MAX_DEPTH {
            return None;
        }
        if anchor > 0 {
            named.insert(anchor, node.clone());
        }
        match open.last_mut() {
            Some((.., items)) => items.push(node),
            None => docs.push(node),
        }
    }
    Some(docs)
}
