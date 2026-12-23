use std::collections::HashSet;
use std::hash::Hash;

#[derive(Debug)]
struct Round<W> {
    mark: u64,
    asked: HashSet<W>,
    drawn: HashSet<W>,
}

#[derive(Debug)]
pub struct Sweeper<W> {
    changed: bool,
    round: Option<Round<W>>,
}

impl<W> Default for Sweeper<W> {
    fn default() -> Sweeper<W> {
        Sweeper {
            changed: false,
            round: None,
        }
    }
}

impl<W: Copy + Eq + Hash> Sweeper<W> {
    pub fn changed(&mut self) {
        self.changed = true;
    }

    pub fn start(&mut self, mark: u64, needed: bool) -> bool {
        if self.round.is_some() || !std::mem::take(&mut self.changed) || !needed {
            return false;
        }
        self.round = Some(Round {
            mark,
            asked: HashSet::new(),
            drawn: HashSet::new(),
        });
        true
    }

    pub fn ask(&mut self, visible: &[W]) -> Vec<W> {
        let Some(round) = self.round.as_mut() else {
            return Vec::new();
        };
        visible
            .iter()
            .copied()
            .filter(|window| round.asked.insert(*window))
            .collect()
    }

    pub fn drew(&mut self, mark: u64, window: W) {
        if let Some(round) = self.round.as_mut().filter(|round| round.mark == mark) {
            round.drawn.insert(window);
        }
    }

    pub fn due(&mut self, visible: &[W]) -> Option<u64> {
        let round = self.round.as_ref()?;
        if !visible.iter().all(|window| round.drawn.contains(window)) {
            return None;
        }
        self.round.take().map(|round| round.mark)
    }
}
