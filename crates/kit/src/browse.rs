#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub sidebar: Option<f32>,
    pub details: Option<f32>,
}

#[derive(Debug, Default)]
pub struct Selection {
    ids: Vec<String>,
    index: Option<usize>,
    opened: bool,
    filled: bool,
}

impl Selection {
    pub fn selected(&self) -> Option<&str> {
        self.index.map(|i| self.ids[i].as_str())
    }

    pub fn opened(&self) -> bool {
        self.opened
    }

    pub fn refresh(&mut self, ids: Vec<String>) -> Option<usize> {
        if ids == self.ids {
            return None;
        }
        let kept = self
            .selected()
            .and_then(|id| ids.iter().position(|s| s == id));
        if kept.is_none() {
            self.opened = false;
        }
        let first_fill = !self.filled && !ids.is_empty();
        self.filled |= first_fill;
        self.ids = ids;
        self.index = kept.or_else(|| first_fill.then_some(0));
        self.index
    }

    pub fn select(&mut self, id: &str) -> bool {
        let Some(i) = self.ids.iter().position(|s| s == id) else {
            return false;
        };
        self.index = Some(i);
        self.open();
        true
    }

    pub fn advance(&mut self, forward: bool) -> Option<usize> {
        let Some(i) = self.index else {
            let last = self.ids.len().checked_sub(1)?;
            self.index = Some(if forward { 0 } else { last });
            return self.index;
        };
        let next = if forward {
            (i + 1).min(self.ids.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        self.index = Some(next);
        Some(next)
    }

    pub fn open(&mut self) {
        self.opened = self.index.is_some();
    }

    pub fn back(&mut self) {
        self.opened = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_reveals_the_same_id_and_removal_exits_details() {
        let mut s = Selection::default();
        assert_eq!(s.refresh(vec!["a".into(), "b".into()]), Some(0));
        assert!(s.select("b"));
        assert_eq!(s.refresh(vec!["b".into(), "a".into()]), Some(0));
        assert!(s.opened());
        assert_eq!(s.selected(), Some("b"));
        assert_eq!(s.refresh(vec!["b".into(), "a".into()]), None);
        assert_eq!(s.refresh(vec!["a".into()]), None);
        assert!(!s.opened());
        assert_eq!(s.selected(), None);
        assert_eq!(s.refresh(vec!["a".into(), "c".into()]), None);
        assert_eq!(s.selected(), None);
        assert!(!s.select("b"));
        assert!(s.select("a"));
        s.refresh(vec![]);
        s.open();
        assert!(!s.opened());
        assert_eq!(s.selected(), None);
        assert_eq!(s.advance(true), None);
    }

    #[test]
    fn a_list_filled_from_empty_selects_its_first_row() {
        let mut s = Selection::default();
        assert_eq!(s.refresh(vec![]), None);
        assert_eq!(s.refresh(vec!["a".into(), "b".into()]), Some(0));
        assert_eq!(s.selected(), Some("a"));
        s.refresh(vec!["b".into()]);
        assert_eq!(s.selected(), None);
        s.refresh(vec![]);
        assert_eq!(s.refresh(vec!["c".into(), "d".into()]), None);
        assert_eq!(s.selected(), None);
        assert_eq!(s.advance(false), Some(1));
        assert_eq!(s.selected(), Some("d"));
        s.refresh(vec!["c".into()]);
        assert_eq!(s.advance(true), Some(0));
    }

    #[test]
    fn arrows_stop_at_the_ends_and_back_keeps_the_selection() {
        let mut s = Selection::default();
        s.refresh(vec!["a".into(), "b".into()]);
        assert_eq!(s.advance(false), Some(0));
        assert_eq!(s.advance(true), Some(1));
        assert_eq!(s.advance(true), Some(1));
        assert!(!s.opened());
        s.open();
        assert!(s.opened());
        s.back();
        assert_eq!(s.selected(), Some("b"));
        assert_eq!(s.advance(false), Some(0));
    }
}
