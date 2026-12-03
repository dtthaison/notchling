use crate::format::{format_with, Arg, Body, Cat, Catalog, Numbers, Part, Text};
use crate::generated::CATALOG;
use crate::numbers::Icu;

struct PlainNumbers(Icu);

impl Numbers for PlainNumbers {
    fn int(&self, n: i64) -> String {
        n.to_string()
    }

    fn category(&self, n: i64) -> Cat {
        self.0.category(n)
    }
}

pub(crate) fn bodies(catalog: Catalog, tag: &str) -> Vec<(&'static str, Body)> {
    let Some(lang) = catalog.language_index(tag) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = catalog
        .modules
        .iter()
        .flat_map(|module| {
            let table = module.tables[lang];
            module
                .keys
                .iter()
                .enumerate()
                .filter_map(move |(index, key)| table.get(index).map(|body| (*key, body)))
        })
        .collect();
    entries.sort_unstable_by_key(|(key, _)| *key);
    entries
}

fn mark(parts: &[Part], numeric: &mut Vec<bool>) {
    for part in parts {
        let (at, num) = match part {
            Part::Lit(_) => continue,
            Part::Str(i) => (*i as usize, false),
            Part::Int(i) => (*i as usize, true),
        };
        if numeric.len() <= at {
            numeric.resize(at + 1, false);
        }
        numeric[at] |= num;
    }
}

fn numeric_of(body: &Body) -> Vec<bool> {
    let mut numeric = Vec::new();
    match body {
        Body::Plain(_) => {}
        Body::Parts(parts) => mark(parts, &mut numeric),
        Body::Plural(selector, variants) => {
            for (_, parts) in variants.iter() {
                mark(parts, &mut numeric);
            }
            let at = *selector as usize;
            if numeric.len() <= at {
                numeric.resize(at + 1, false);
            }
            numeric[at] = true;
        }
    }
    numeric
}

fn name_of(cat: Cat) -> &'static str {
    match cat {
        Cat::Zero => "zero",
        Cat::One => "one",
        Cat::Two => "two",
        Cat::Few => "few",
        Cat::Many => "many",
        Cat::Other => "other",
    }
}

pub fn messages(tag: &str) -> Vec<(&'static str, Vec<bool>)> {
    messages_in(CATALOG, tag)
}

pub(crate) fn messages_in(catalog: Catalog, tag: &str) -> Vec<(&'static str, Vec<bool>)> {
    bodies(catalog, tag)
        .into_iter()
        .map(|(key, body)| (key, numeric_of(&body)))
        .collect()
}

pub fn plural_categories(tag: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    bodies(CATALOG, tag)
        .into_iter()
        .filter_map(|(key, body)| match body {
            Body::Plural(_, variants) => {
                Some((key, variants.iter().map(|(c, _)| name_of(*c)).collect()))
            }
            _ => None,
        })
        .collect()
}

pub fn reachable_categories(tag: &str) -> Vec<&'static str> {
    let icu = Icu::new(tag, None);
    let mut found: Vec<&'static str> = Vec::new();
    for n in (0..=200).chain([1000, 1_000_000]) {
        let name = name_of(icu.category(n));
        if !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

pub fn format_plain_numbers(tag: &str, key: &str, args: &[Arg<'_>]) -> Option<String> {
    format_in(CATALOG, tag, key, args)
}

pub(crate) fn format_in(
    catalog: Catalog,
    tag: &str,
    key: &str,
    args: &[Arg<'_>],
) -> Option<String> {
    let lang = catalog.language_index(tag)?;
    let Text(module, index) = catalog.find(key)?;
    let body = catalog.module(module)?.tables[lang].get(index as usize)?;
    Some(format_with(
        &body,
        args,
        &PlainNumbers(Icu::new(tag, None)),
        false,
    ))
}
