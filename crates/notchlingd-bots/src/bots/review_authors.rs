use crate::delivery_facts::{is_trusted, trusted_of};
use notchling_work::delivery::config;
use notchling_work::github::{GitHub, Pull, Repo};
use std::collections::HashMap;

pub(super) struct OwnAuthors<'a> {
    github: &'a dyn GitHub,
    repo: &'a Repo,
    listed: &'a [String],
    read: HashMap<String, Vec<String>>,
    unread: bool,
}

impl<'a> OwnAuthors<'a> {
    pub(super) fn new(github: &'a dyn GitHub, repo: &'a Repo, listed: &'a [String]) -> Self {
        OwnAuthors {
            github,
            repo,
            listed,
            read: HashMap::new(),
            unread: false,
        }
    }

    pub(super) fn unread(&self) -> bool {
        self.unread
    }

    pub(super) fn trusted_for(&mut self, pull: &Pull) -> Vec<String> {
        let mut trusted = self.listed.to_vec();
        if self.asks(pull) && is_trusted(self.named_on(&pull.base_ref), &pull.author) {
            trusted.push(pull.author.clone());
        }
        trusted
    }

    fn asks(&self, pull: &Pull) -> bool {
        let here = self.repo.full();
        !pull.closed
            && pull
                .head_repo
                .as_deref()
                .is_some_and(|head| head.eq_ignore_ascii_case(&here))
            && !pull.author.eq_ignore_ascii_case(self.repo.owner())
            && !is_trusted(self.listed, &pull.author)
    }

    fn named_on(&mut self, base: &str) -> &[String] {
        if !self.read.contains_key(base) {
            let named = match self.github.file_at(self.repo, config::FILE, base) {
                Ok(text) => text
                    .and_then(|text| config::parse_lenient(&text).ok())
                    .map(|config| trusted_of(&config))
                    .unwrap_or_default(),
                Err(_) => {
                    self.unread = true;
                    Vec::new()
                }
            };
            self.read.insert(base.to_string(), named);
        }
        self.read.get(base).map(Vec::as_slice).unwrap_or_default()
    }
}
