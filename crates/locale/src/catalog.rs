#![allow(long_running_const_eval)]

use crate::generated::SOURCE;

pub(crate) use crate::format::{Body, Cat, Part, Text};

type Row = (&'static str, Body);

const EMPTY: u16 = u16::MAX;

#[derive(Clone, Copy)]
pub(crate) struct Module {
    pub(crate) words: &'static [Row],
    pub(crate) translated: &'static [&'static [Row]],
}

#[derive(Clone, Copy)]
pub(crate) struct Source {
    pub(crate) languages: &'static [&'static str],
    pub(crate) modules: &'static [Module],
}

impl Source {
    pub(crate) const fn words(self) -> usize {
        let mut count = 0;
        let mut module = 0;
        while module < self.modules.len() {
            count += self.modules[module].words.len();
            module += 1;
        }
        count
    }

    pub(crate) const fn cells(self) -> usize {
        self.words() * self.languages.len()
    }

    pub(crate) const fn slots(self) -> usize {
        (self.words() * 2 + 1).next_power_of_two()
    }
}

pub(crate) const fn id_of(key: &str) -> u32 {
    let bytes = key.as_bytes();
    let mut value: u32 = 0x811c_9dc5;
    let mut at = 0;
    while at < bytes.len() {
        value = (value ^ bytes[at] as u32).wrapping_mul(0x0100_0193);
        at += 1;
    }
    value
}

const fn slot_of(id: u32, ids: &[u32], slots: &[u16]) -> usize {
    let mask = slots.len() - 1;
    let mut slot = id as usize & mask;
    while slots[slot] != EMPTY && ids[slots[slot] as usize] != id {
        slot = (slot + 1) & mask;
    }
    slot
}

pub(crate) struct Table<const WORDS: usize, const SLOTS: usize, const CELLS: usize> {
    ids: [u32; WORDS],
    keys: [&'static str; WORDS],
    bodies: [Option<Body>; CELLS],
    slots: [u16; SLOTS],
}

impl<const WORDS: usize, const SLOTS: usize, const CELLS: usize> Table<WORDS, SLOTS, CELLS> {
    pub(crate) const fn build(source: Source) -> Self {
        assert!(WORDS < EMPTY as usize, "too many words for a u16 slot");
        let mut table = Self {
            ids: [0; WORDS],
            keys: [""; WORDS],
            bodies: [None; CELLS],
            slots: [EMPTY; SLOTS],
        };
        let mut next = 0;
        let mut module = 0;
        while module < source.modules.len() {
            let words = source.modules[module].words;
            let mut row = 0;
            while row < words.len() {
                let (key, body) = words[row];
                let id = id_of(key);
                let slot = slot_of(id, &table.ids, &table.slots);
                assert!(table.slots[slot] == EMPTY, "two words share an id");
                table.slots[slot] = next as u16;
                table.ids[next] = id;
                table.keys[next] = key;
                table.bodies[next] = Some(body);
                next += 1;
                row += 1;
            }
            table.translate(source.modules[module].translated);
            module += 1;
        }
        table
    }

    const fn translate(&mut self, translated: &[&[Row]]) {
        let mut language = 0;
        while language < translated.len() {
            let rows = translated[language];
            let mut row = 0;
            while row < rows.len() {
                let (key, body) = rows[row];
                let at = self.slots[slot_of(id_of(key), &self.ids, &self.slots)];
                assert!(at != EMPTY, "a translated word is missing in English");
                self.bodies[(language + 1) * WORDS + at as usize] = Some(body);
                row += 1;
            }
            language += 1;
        }
    }

    pub(crate) const fn catalog(&'static self, languages: &'static [&'static str]) -> Catalog {
        Catalog {
            languages,
            ids: &self.ids,
            keys: &self.keys,
            bodies: &self.bodies,
            slots: &self.slots,
        }
    }
}

macro_rules! catalog {
    ($source:expr) => {{
        const FROM: $crate::catalog::Source = $source;
        static TABLE: $crate::catalog::Table<{ FROM.words() }, { FROM.slots() }, { FROM.cells() }> =
            $crate::catalog::Table::build(FROM);
        TABLE.catalog(FROM.languages)
    }};
}

#[cfg(test)]
pub(crate) use catalog;

#[derive(Clone, Copy)]
pub(crate) struct Catalog {
    pub(crate) languages: &'static [&'static str],
    pub(crate) keys: &'static [&'static str],
    ids: &'static [u32],
    bodies: &'static [Option<Body>],
    slots: &'static [u16],
}

impl Catalog {
    pub(crate) const fn position(&self, text: Text) -> Option<usize> {
        let at = self.slots[slot_of(text.0, self.ids, self.slots)];
        if at == EMPTY {
            return None;
        }
        Some(at as usize)
    }

    pub(crate) const fn body(&self, language: usize, position: usize) -> Option<Body> {
        self.bodies[language * self.keys.len() + position]
    }

    pub(crate) fn language_index(&self, tag: &str) -> Option<usize> {
        self.languages.iter().position(|lang| *lang == tag)
    }

    pub(crate) fn find(&self, key: &str) -> Option<Text> {
        let text = Text(id_of(key));
        (self.keys[self.position(text)?] == key).then_some(text)
    }
}

pub(crate) static CATALOG: Catalog = catalog!(SOURCE);
