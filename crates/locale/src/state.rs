use std::collections::HashMap;
use std::sync::OnceLock;

use crate::choose::Choice;
use crate::format::{format_with, Arg, Body, Catalog, Text};
use crate::generated::CATALOG;
use crate::numbers::Icu;
use crate::pseudo;

type Cache = Box<[OnceLock<&'static str>]>;

pub(crate) struct Active {
    tag: &'static str,
    catalog: Catalog,
    chain: Vec<usize>,
    pseudo: bool,
    mark_fallback: bool,
    numbers: Icu,
    cache: HashMap<u16, Cache>,
}

impl Active {
    pub(crate) fn new(choice: &Choice) -> Active {
        Active::with_catalog(choice, CATALOG)
    }

    pub(crate) fn with_catalog(choice: &Choice, catalog: Catalog) -> Active {
        let mut chain = Vec::new();
        if let Some(chosen) = catalog.language_index(choice.tag) {
            chain.push(chosen);
        }
        if let Some((parent, _)) = choice.tag.rsplit_once('-') {
            if let Some(at) = catalog.language_index(parent) {
                chain.push(at);
            }
        }
        if !chain.contains(&0) {
            chain.push(0);
        }
        let cache = if choice.pseudo || choice.mark_fallback {
            catalog
                .modules
                .iter()
                .map(|module| {
                    let entries = (0..module.keys.len()).map(|_| OnceLock::new()).collect();
                    (module.id, entries)
                })
                .collect()
        } else {
            HashMap::new()
        };
        Active {
            tag: choice.tag,
            catalog,
            chain,
            pseudo: choice.pseudo,
            mark_fallback: choice.mark_fallback,
            numbers: Icu::new(choice.tag, choice.region.as_deref()),
            cache,
        }
    }

    pub(crate) fn tag(&self) -> &'static str {
        self.tag
    }

    pub(crate) fn numbers(&self) -> &Icu {
        &self.numbers
    }

    fn find(&self, text: Text) -> Option<(Body, bool)> {
        let module = self.catalog.module(text.0)?;
        self.chain.iter().enumerate().find_map(|(pos, index)| {
            let body = module.tables.get(*index)?.get(text.1 as usize)?;
            Some((body, pos > 0))
        })
    }

    pub(crate) fn get(&self, text: Text) -> &'static str {
        let Some((body, fell)) = self.find(text) else {
            return "";
        };
        let Body::Plain(plain) = body else {
            return "";
        };
        let marked = self.mark_fallback && fell;
        if !self.pseudo && !marked {
            return plain;
        }
        let build = || -> &'static str {
            let mut out = if self.pseudo {
                pseudo::transform(plain)
            } else {
                plain.to_string()
            };
            if marked {
                out = format!("\u{2039}{out}\u{203a}");
            }
            Box::leak(out.into_boxed_str())
        };
        match self
            .cache
            .get(&text.0)
            .and_then(|module| module.get(text.1 as usize))
        {
            Some(slot) => slot.get_or_init(build),
            None => build(),
        }
    }

    pub(crate) fn format(&self, text: Text, args: &[Arg<'_>]) -> String {
        let Some((body, fell)) = self.find(text) else {
            return String::new();
        };
        let mut out = format_with(&body, args, &self.numbers, self.pseudo);
        if self.pseudo {
            out = pseudo::wrap(&out);
        }
        if self.mark_fallback && fell {
            out = format!("\u{2039}{out}\u{203a}");
        }
        out
    }
}

static ACTIVE: OnceLock<Active> = OnceLock::new();
static ENGLISH: OnceLock<Active> = OnceLock::new();

pub(crate) fn current() -> &'static Active {
    match ACTIVE.get() {
        Some(active) => active,
        None => ENGLISH.get_or_init(|| {
            Active::new(&Choice {
                tag: "en",
                pseudo: false,
                region: None,
                mark_fallback: false,
            })
        }),
    }
}

pub(crate) fn set(choice: &Choice) -> bool {
    ACTIVE.set(Active::new(choice)).is_ok()
}
