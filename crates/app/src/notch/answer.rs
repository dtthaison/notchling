use notchling_engine::transcript::snapshot::PendingQuestion;
use notchling_locale as t;

use crate::acting::{Answer, Decision};

pub fn permission_choices(can_always_allow: bool) -> Vec<(Decision, &'static str, &'static str)> {
    let mut choices = vec![(
        Decision::Allow,
        t::consent::notch_allow(),
        t::consent::notch_allow_detail(),
    )];
    if can_always_allow {
        choices.push((
            Decision::Always,
            t::consent::notch_always(),
            t::consent::notch_always_detail(),
        ));
    }
    choices.push((
        Decision::Deny,
        t::consent::notch_deny(),
        t::consent::notch_deny_detail(),
    ));
    choices
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    None,
    Options(Vec<usize>),
    Multi(Vec<usize>),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub title: String,
    pub answered: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuestionDraft {
    tool_use_id: String,
    pub tab: usize,
    picks: Vec<Pick>,
    typed: Vec<String>,
}

impl QuestionDraft {
    pub fn new(q: &PendingQuestion) -> QuestionDraft {
        QuestionDraft {
            tool_use_id: q.tool_use_id.clone(),
            tab: 0,
            picks: q
                .items
                .iter()
                .map(|item| {
                    if item.multi_select {
                        Pick::Multi(Vec::new())
                    } else {
                        Pick::None
                    }
                })
                .collect(),
            typed: vec![String::new(); q.items.len()],
        }
    }

    pub fn follow(&mut self, q: &PendingQuestion) {
        if self.tool_use_id != q.tool_use_id || self.picks.len() != q.items.len() {
            *self = QuestionDraft::new(q);
        }
    }

    pub fn is_for(&self, q: &PendingQuestion) -> bool {
        self.tool_use_id == q.tool_use_id
    }

    pub fn tabs(&self, q: &PendingQuestion) -> Vec<Tab> {
        q.items
            .iter()
            .enumerate()
            .map(|(i, item)| Tab {
                title: if item.header.trim().is_empty() {
                    t::notch::question_tab(i + 1)
                } else {
                    item.header.clone()
                },
                answered: self.answered(i),
                selected: i == self.tab,
            })
            .collect()
    }

    pub fn select_tab(&mut self, tab: usize) {
        if tab < self.picks.len() {
            self.tab = tab;
        }
    }

    pub fn answered(&self, tab: usize) -> bool {
        match self.picks.get(tab) {
            Some(Pick::Options(picked)) => !picked.is_empty(),
            Some(Pick::Multi(picked)) => !picked.is_empty() || !self.typed(tab).trim().is_empty(),
            Some(Pick::Text(_)) => true,
            Some(Pick::None) | None => false,
        }
    }

    pub fn is_picked(&self, tab: usize, option: usize) -> bool {
        matches!(self.picks.get(tab), Some(Pick::Options(p) | Pick::Multi(p)) if p.contains(&option))
    }

    pub fn text_answer(&self, tab: usize) -> Option<&str> {
        match self.picks.get(tab) {
            Some(Pick::Text(t)) => Some(t),
            _ => None,
        }
    }

    pub fn choose(&mut self, q: &PendingQuestion, option: usize) -> Option<Vec<Answer>> {
        let item = q.items.get(self.tab)?;
        if option == 0 || option > item.options.len() {
            return None;
        }
        let pick = self.picks.get_mut(self.tab)?;
        if let Pick::Multi(picked) = pick {
            if let Some(at) = picked.iter().position(|p| *p == option) {
                picked.remove(at);
            } else {
                picked.push(option);
                picked.sort_unstable();
            }
            return None;
        }
        *pick = Pick::Options(vec![option]);
        if q.items.len() == 1 {
            return self.answers(q);
        }
        self.advance();
        None
    }

    pub fn typed(&self, tab: usize) -> &str {
        self.typed.get(tab).map(String::as_str).unwrap_or("")
    }

    pub fn typed_mut(&mut self) -> Option<&mut String> {
        self.typed.get_mut(self.tab)
    }

    pub fn set_typed(&mut self, text: &str) {
        if let Some(typed) = self.typed.get_mut(self.tab) {
            *typed = text.to_owned();
        }
    }

    pub fn id(&self) -> &str {
        &self.tool_use_id
    }

    pub fn shown_text(&self, tab: usize) -> String {
        match self.text_answer(tab) {
            Some(answer) if self.typed(tab).is_empty() => answer.to_owned(),
            _ => self.typed(tab).to_owned(),
        }
    }

    pub fn submit_text(&mut self, q: &PendingQuestion) -> Option<Vec<Answer>> {
        let item = q.items.get(self.tab)?;
        let text = self.typed.get(self.tab)?.trim();
        if text.is_empty() {
            return None;
        }
        if !item.multi_select {
            self.picks[self.tab] = Pick::Text(text.to_owned());
            self.typed[self.tab].clear();
        }
        if q.items.len() == 1 {
            return self.answers(q);
        }
        self.advance();
        None
    }

    pub fn next(&mut self) {
        self.advance();
    }

    fn advance(&mut self) {
        let n = self.picks.len();
        if let Some(next) = (1..=n)
            .map(|step| (self.tab + step) % n)
            .find(|&t| !self.answered(t))
        {
            self.tab = next;
        }
    }

    pub fn complete(&self) -> bool {
        !self.picks.is_empty() && (0..self.picks.len()).all(|t| self.answered(t))
    }

    pub fn answers(&self, q: &PendingQuestion) -> Option<Vec<Answer>> {
        if !self.is_for(q) || !self.complete() {
            return None;
        }
        self.picks
            .iter()
            .enumerate()
            .map(|(tab, p)| match p {
                Pick::Options(picked) => Some(Answer::Options(picked.clone())),
                Pick::Multi(picked) => {
                    let text = self.typed(tab).trim();
                    if text.is_empty() {
                        Some(Answer::Options(picked.clone()))
                    } else if picked.is_empty() {
                        Some(Answer::Text(text.to_owned()))
                    } else {
                        Some(Answer::OptionsWithText {
                            options: picked.clone(),
                            text: text.to_owned(),
                        })
                    }
                }
                Pick::Text(text) => Some(Answer::Text(text.clone())),
                Pick::None => None,
            })
            .collect()
    }

    pub fn needs_submit(q: &PendingQuestion) -> bool {
        q.items.len() > 1 || q.items.iter().any(|i| i.multi_select)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::transcript::snapshot::QuestionItem;

    fn item(header: &str, options: &[&str], multi: bool) -> QuestionItem {
        QuestionItem {
            header: header.into(),
            question: format!("{header}?"),
            options: options.iter().map(|o| o.to_string()).collect(),
            details: vec![String::new(); options.len()],
            multi_select: multi,
        }
    }

    fn three() -> PendingQuestion {
        PendingQuestion {
            tool_use_id: "hook:q1".into(),
            items: vec![
                item("Database", &["Postgres", "SQLite"], false),
                item("", &["Auth", "Billing", "Search"], true),
                item("Deploy", &["Now", "Later"], false),
            ],
        }
    }

    #[test]
    fn tabs_name_each_question_and_mark_the_answered() {
        let q = three();
        let mut d = QuestionDraft::new(&q);
        let titles: Vec<String> = d.tabs(&q).into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Database", "Question 2", "Deploy"]);
        assert!(d.tabs(&q)[0].selected);
        assert_eq!(d.choose(&q, 2), None);
        let tabs = d.tabs(&q);
        assert!(tabs[0].answered && !tabs[1].answered);
        assert!(tabs[1].selected, "a single pick moves on");
    }

    #[test]
    fn multi_select_toggles_and_stays() {
        let q = three();
        let mut d = QuestionDraft::new(&q);
        d.select_tab(1);
        d.choose(&q, 3);
        d.choose(&q, 1);
        assert_eq!(d.tab, 1);
        assert!(d.is_picked(1, 1) && d.is_picked(1, 3) && !d.is_picked(1, 2));
        d.choose(&q, 3);
        assert!(!d.is_picked(1, 3));
        d.choose(&q, 1);
        assert!(!d.answered(1), "nothing picked is no answer");
        d.choose(&q, 2);
        d.next();
        assert_eq!(d.tab, 2, "Next goes to the next unanswered");
        d.choose(&q, 1);
        assert_eq!(d.tab, 0, "wrapping round");
    }

    #[test]
    fn answers_come_in_question_order_once_complete() {
        let q = three();
        let mut d = QuestionDraft::new(&q);
        d.select_tab(2);
        d.choose(&q, 1);
        assert_eq!(d.answers(&q), None);
        d.select_tab(1);
        d.choose(&q, 3);
        d.choose(&q, 1);
        d.select_tab(0);
        d.typed_mut().unwrap().push_str("  MySQL ");
        assert_eq!(d.submit_text(&q), None);
        assert_eq!(d.text_answer(0), Some("MySQL"));
        assert_eq!(d.typed(0), "");
        assert!(d.complete());
        assert_eq!(
            d.answers(&q),
            Some(vec![
                Answer::Text("MySQL".into()),
                Answer::Options(vec![1, 3]),
                Answer::Options(vec![1]),
            ])
        );
        d.select_tab(2);
        d.choose(&q, 2);
        assert_eq!(d.answers(&q).unwrap()[2], Answer::Options(vec![2]));
    }

    #[test]
    fn a_lone_single_question_sends_on_its_pick() {
        let q = PendingQuestion {
            tool_use_id: "t1".into(),
            items: vec![item("Target", &["Prod", "Staging"], false)],
        };
        assert!(!QuestionDraft::needs_submit(&q));
        assert!(QuestionDraft::needs_submit(&three()));
        let mut d = QuestionDraft::new(&q);
        assert_eq!(d.choose(&q, 9), None, "out of range");
        assert_eq!(d.choose(&q, 0), None);
        assert_eq!(d.choose(&q, 2), Some(vec![Answer::Options(vec![2])]));
        let mut typed = QuestionDraft::new(&q);
        assert_eq!(typed.submit_text(&q), None, "empty text is ignored");
        typed.typed_mut().unwrap().push_str("Local");
        assert_eq!(
            typed.submit_text(&q),
            Some(vec![Answer::Text("Local".into())])
        );
    }

    #[test]
    fn the_field_text_follows_the_tab_and_shows_a_sent_answer() {
        let q = three();
        let mut d = QuestionDraft::new(&q);
        assert_eq!(d.shown_text(0), "");
        d.set_typed("  MySQL ");
        assert_eq!(d.typed(0), "  MySQL ");
        assert_eq!(d.shown_text(0), "  MySQL ");
        d.submit_text(&q);
        assert_eq!(d.typed(0), "");
        assert_eq!(d.shown_text(0), "MySQL", "a sent answer stays in the field");
        d.select_tab(1);
        assert_eq!(d.shown_text(1), "");
        d.set_typed("x");
        d.select_tab(0);
        assert_eq!(d.typed(1), "x");
        assert_eq!(d.id(), "hook:q1");
    }

    #[test]
    fn a_new_question_starts_over() {
        let q = three();
        let mut d = QuestionDraft::new(&q);
        d.choose(&q, 1);
        d.follow(&q);
        assert!(d.answered(0), "the same question keeps its picks");
        let other = PendingQuestion {
            tool_use_id: "hook:q2".into(),
            ..three()
        };
        d.follow(&other);
        assert!(!d.answered(0) && d.tab == 0);
        assert_eq!(
            d.answers(&q),
            None,
            "answers only for the question it holds"
        );
    }
}
