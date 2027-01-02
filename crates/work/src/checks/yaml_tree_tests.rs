use super::yaml_tree::{parse, Entry, Kind, Node, MAX_DEPTH, MAX_WEIGHT};
use std::rc::Rc;

fn root(text: &str) -> Rc<Node> {
    let mut docs = parse(text).unwrap();
    assert_eq!(docs.len(), 1, "{text}");
    docs.remove(0)
}

fn said(node: &Node) -> String {
    match &node.kind {
        Kind::Text(text) => text.clone(),
        Kind::List(items) => {
            let items: Vec<String> = items.iter().map(|item| said(item)).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Map(entries) => {
            let each = entries.iter();
            let each: Vec<String> = each
                .map(|e| format!("{}@{}={}", e.key, e.line, said(&e.value)))
                .collect();
            format!("{{{}}}", each.join(","))
        }
        Kind::Unknown(_) => "?".to_string(),
    }
}

#[test]
fn aliases_and_merges_are_resolved() {
    let text = "a: &a\n  x: 1\n  y: 2\nb:\n  <<: *a\n  y: 3\nc: [*a, z]\n";
    assert_eq!(
        said(&root(text)),
        "{a@0={x@1=1,y@2=2},b@3={y@5=3,x@1=1},c@6=[{x@1=1,y@2=2},z]}"
    );
    let first = "a: &a {x: 1}\nb: &b {x: 2, y: 2}\nc:\n  <<: [*a, *b]\n";
    let merged = root(first);
    assert_eq!(said(merged.get("c").unwrap()), "{x@0=1,y@1=2}");
    assert!(parse("a: 1\na: 2\n").is_none(), "a key given twice");
}

#[test]
fn lines_and_texts_are_told_apart() {
    let text = "run: |\n  one\n  two\nmore: >-\n  one\n  two\nnone: ~\nempty:\nquoted: \"~\"\n";
    let node = root(text);
    let of = |key: &str| {
        let value = node.get(key).unwrap();
        (value.text().unwrap().to_string(), value.line)
    };
    assert_eq!(of("run"), ("one\ntwo\n".to_string(), 1));
    assert_eq!(of("more"), ("one two".to_string(), 3));
    assert_eq!(of("none").0, "");
    assert_eq!(of("empty").0, "");
    assert_eq!(of("quoted").0, "~");
}

#[test]
fn a_tag_that_is_not_yamls_own_is_unknown() {
    let text = "a: !reference [.x, script]\nb: !!str 5\nc: !env X\nd: !o {a: 1}\n";
    assert_eq!(said(&root(text)), "{a@0=?,b@1=5,c@2=?,d@3=?}");
}

#[test]
fn every_document_is_read() {
    let docs = parse("spec: 1\n---\njob: 2\n").unwrap();
    let all: Vec<String> = docs.iter().map(|doc| said(doc)).collect();
    assert_eq!(all, ["{spec@0=1}", "{job@2=2}"]);
    assert!(parse("").unwrap().is_empty());
}

#[test]
fn what_is_broken_or_too_much_is_not_read() {
    for broken in ["a: [", "a: *gone", "a: &a [*a]", "<<: 5", "a: b: c: d"] {
        assert!(parse(broken).is_none(), "{broken}");
    }
    let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    assert!(parse(&nested(MAX_DEPTH)).is_some());
    assert!(parse(&nested(MAX_DEPTH + 1)).is_none());
    assert!(parse(&nested(30_000)).is_none());
    let ten = |of: &str| [of; 10].join(",");
    let mut text = format!("a0: &a0 [{}]\n", ten("x"));
    for n in 1..30 {
        text += &format!("a{n}: &a{n} [{}]\n", ten(&format!("*a{}", n - 1)));
    }
    assert!(parse(&text).is_none());
    let long = format!("a: &a {}\nb: [{}]\n", "x".repeat(20_000), ten("*a"));
    assert!(parse(&long).is_some());
    let used = vec!["*a"; MAX_WEIGHT / 1000].join(",");
    let much = format!("a: &a {}\nb: [{used}]\n", "x".repeat(20_000));
    assert!(parse(&much).is_none());
}

#[test]
fn a_key_is_found_wherever_it_is() {
    let node = root("a:\n  - b: 1\n  - c:\n      d: [5]\n");
    let of = |found: &Entry| Some((found.line, found.value.texts().concat()));
    assert_eq!(node.find("d", &of), Some((3, "5".to_string())));
    assert!(node.find("e", &of).is_none());
    let twice = root("a:\n  d: no\nb:\n  d: yes\n");
    let yes = |found: &Entry| (found.value.text() == Some("yes")).then_some(found.line);
    assert_eq!(twice.find("d", &yes), Some(3), "it goes on after a no");
}
