use crate::audit_line::{read_head, seal_of, signed_part, LineHead};
use crate::field::Seal;

pub const CHAIN_STARTED: &str = "audit.chain_started";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckResult {
    Intact,
    Broken,
    Gap,
    TailMissing,
    FileMissing,
    Unanchored,
    Unsealed,
    Resumed,
}

impl CheckResult {
    pub fn name(self) -> &'static str {
        match self {
            CheckResult::Intact => "intact",
            CheckResult::Broken => "broken",
            CheckResult::Gap => "gap",
            CheckResult::TailMissing => "tail_missing",
            CheckResult::FileMissing => "file_missing",
            CheckResult::Unanchored => "unanchored",
            CheckResult::Unsealed => "unsealed",
            CheckResult::Resumed => "resumed",
        }
    }

    pub fn is_warning(self) -> bool {
        !matches!(self, CheckResult::Intact | CheckResult::Resumed)
    }
}

pub struct CheckInput<'a> {
    pub key: Option<&'a [u8; 32]>,
    pub months: &'a [(u32, Option<&'a str>)],
    pub anchor: Option<&'a Seal>,
    pub checkpoint: Option<(u64, &'a Seal)>,
    pub from_n: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckOutcome {
    pub result: CheckResult,
    pub from_n: u64,
    pub to_n: u64,
    pub first_bad_n: Option<u64>,
    pub last_sealed: Option<(u64, Seal)>,
    pub unsealed_stretch: Option<(u64, u64)>,
}

#[derive(Default)]
struct Found {
    broken: Option<u64>,
    gap: Option<u64>,
    file_missing: bool,
    tail_missing: Option<u64>,
    unanchored: Option<u64>,
}

#[derive(Clone, Default)]
struct Chain {
    broken: Option<(u64, u64)>,
    unanchored: Option<u64>,
    last_sealed: Option<(u64, Seal)>,
    unsealed_start: Option<u64>,
    unsealed_end: Option<u64>,
    resumed: Option<(u64, u64)>,
}

#[derive(Clone)]
pub struct Walk<'k> {
    key: Option<&'k [u8; 32]>,
    anchor: Option<Seal>,
    checkpoint: Option<(u64, Seal)>,
    from_n: Option<u64>,
    lines: u64,
    broken: Option<(u64, u64)>,
    gap: Option<u64>,
    file_missing: bool,
    tail_missing: Option<u64>,
    first_n: Option<u64>,
    last_n: Option<u64>,
    chain: Chain,
}

fn precedence(found: &Found, unsealed_at_end: bool, resumed: bool) -> (CheckResult, Option<u64>) {
    if let Some(n) = found.broken {
        return (CheckResult::Broken, Some(n));
    }
    if let Some(n) = found.gap {
        return (CheckResult::Gap, Some(n));
    }
    if found.file_missing {
        return (CheckResult::FileMissing, None);
    }
    if let Some(n) = found.tail_missing {
        return (CheckResult::TailMissing, Some(n));
    }
    if let Some(n) = found.unanchored {
        return (CheckResult::Unanchored, Some(n));
    }
    if unsealed_at_end {
        return (CheckResult::Unsealed, None);
    }
    if resumed {
        return (CheckResult::Resumed, None);
    }
    (CheckResult::Intact, None)
}

fn first<T>(slot: &mut Option<T>, value: T) {
    if slot.is_none() {
        *slot = Some(value);
    }
}

fn starts_chain(head: &LineHead) -> bool {
    head.kind == CHAIN_STARTED && head.prev.is_none() && head.seal.is_some()
}

impl<'k> Walk<'k> {
    pub fn new(
        key: Option<&'k [u8; 32]>,
        anchor: Option<Seal>,
        checkpoint: Option<(u64, Seal)>,
        from_n: Option<u64>,
    ) -> Walk<'k> {
        Walk {
            key,
            anchor,
            checkpoint,
            from_n,
            lines: 0,
            broken: None,
            gap: None,
            file_missing: false,
            tail_missing: None,
            first_n: None,
            last_n: None,
            chain: Chain::default(),
        }
    }

    pub fn missing_month(&mut self) {
        self.file_missing = true;
    }

    pub fn unreadable_line(&mut self) {
        self.lines += 1;
        let n = self.last_n.map_or(0, |n| n + 1);
        first(&mut self.broken, (self.lines, n));
    }

    pub fn line(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let Some(head) = read_head(text) else {
            self.unreadable_line();
            return;
        };
        self.lines += 1;
        let skipped = self.follow(&head);
        if starts_chain(&head) {
            self.chain = Chain::default();
        }
        self.link(text, head, skipped);
    }

    fn follow(&mut self, head: &LineHead) -> bool {
        self.first_n.get_or_insert(head.n);
        let mut skipped = false;
        match self.last_n {
            Some(previous) if head.n == previous + 1 => {}
            Some(previous) if head.n > previous + 1 => {
                first(&mut self.gap, head.n);
                skipped = true;
            }
            Some(_) => first(&mut self.broken, (self.lines, head.n)),
            None => {}
        }
        self.last_n = Some(head.n);
        if let Some((cn, cseal)) = &self.checkpoint {
            if head.n == *cn && head.seal.as_ref() != Some(cseal) {
                first(&mut self.tail_missing, head.n);
            }
        }
        skipped
    }

    fn link(&mut self, text: &str, head: LineHead, skipped: bool) {
        let at = self.lines;
        let chain = &mut self.chain;
        let Some(seal) = head.seal else {
            chain.unsealed_start.get_or_insert(head.n);
            chain.unsealed_end = Some(head.n);
            return;
        };
        if let Some(key) = self.key {
            let expected = signed_part(text).map(|part| seal_of(key, part.as_bytes()));
            if expected.as_ref() != Some(&seal) {
                first(&mut chain.broken, (at, head.n));
            }
        }
        match (&head.prev, &chain.last_sealed) {
            (None, None) => {}
            (None, Some(_)) => {
                if head.kind != CHAIN_STARTED {
                    first(&mut chain.broken, (at, head.n));
                }
            }
            (Some(prev), Some((_, last))) => {
                if prev != last && !skipped {
                    first(&mut chain.broken, (at, head.n));
                }
            }
            (Some(prev), None) => {
                if self.anchor.as_ref() != Some(prev) {
                    first(&mut chain.unanchored, head.n);
                }
            }
        }
        if let (Some(start), Some(end)) = (chain.unsealed_start, chain.unsealed_end) {
            chain.resumed = Some((start, end));
        }
        chain.unsealed_start = None;
        chain.unsealed_end = None;
        chain.last_sealed = Some((head.n, seal));
    }

    pub fn finish(self) -> CheckOutcome {
        let chain = self.chain;
        let mut found = Found {
            broken: [self.broken, chain.broken]
                .into_iter()
                .flatten()
                .min_by_key(|(at, _)| *at)
                .map(|(_, n)| n),
            gap: self.gap,
            file_missing: self.file_missing,
            tail_missing: self.tail_missing,
            unanchored: chain.unanchored,
        };
        if let Some((cn, _)) = self.checkpoint {
            let below_range = self.first_n.is_some_and(|f| cn < f);
            if !below_range && self.last_n.is_none_or(|last| last < cn) {
                first(&mut found.tail_missing, cn);
            }
        }

        let unsealed_at_end = chain.unsealed_start.is_some();
        let (result, first_bad_n) = precedence(&found, unsealed_at_end, chain.resumed.is_some());
        let unsealed_stretch = match (chain.unsealed_start, chain.unsealed_end) {
            (Some(start), Some(end)) => Some((start, end)),
            _ => chain.resumed,
        };
        CheckOutcome {
            result,
            from_n: self.from_n.or(self.first_n).unwrap_or(0),
            to_n: self.last_n.unwrap_or(0),
            first_bad_n,
            last_sealed: chain.last_sealed,
            unsealed_stretch,
        }
    }
}

pub fn check(input: &CheckInput) -> CheckOutcome {
    let mut walk = Walk::new(
        input.key,
        input.anchor.cloned(),
        input.checkpoint.map(|(n, seal)| (n, seal.clone())),
        input.from_n,
    );
    for (_, text) in input.months {
        match text {
            None => walk.missing_month(),
            Some(text) => text.lines().for_each(|line| walk.line(line)),
        }
    }
    walk.finish()
}
