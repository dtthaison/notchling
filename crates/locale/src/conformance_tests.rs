#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::format::Body;
use crate::testing::{bodies, format_in, messages_in};

#[allow(unused_imports)]
#[rustfmt::skip]
#[path = "../../../tools/locale/tests/golden/generated/mod.rs"]
mod fixture;

#[path = "../tests/all/fluent_ref/mod.rs"]
mod fluent_ref;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/locale/tests/fixtures/tree")
}

fn run(tag: &str) -> usize {
    let catalog = fixture::CATALOG;
    fluent_ref::compare(&root(), tag, messages_in(catalog, tag), &|key, args| {
        format_in(catalog, tag, key, args)
    })
}

#[test]
fn the_fixture_tables_match_fluent_in_english() {
    assert!(run("en") > 20);
}

#[test]
fn the_fixture_tables_match_fluent_in_partial_languages() {
    assert!(run("pt") >= 2);
    assert!(run("pt-BR") >= 1);
}

#[test]
fn the_fixture_has_plurals_numbers_and_terms() {
    let all = bodies(fixture::CATALOG, "en");
    assert!(all.iter().any(|(_, b)| matches!(b, Body::Plural(..))));
    assert!(all.iter().any(|(_, b)| matches!(b, Body::Parts(_))));
}
