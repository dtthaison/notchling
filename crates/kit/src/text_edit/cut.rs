use unicode_segmentation::UnicodeSegmentation;

pub fn one_line(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.graphemes(true).count() <= limit {
        return flat;
    }
    let kept: String = flat.graphemes(true).take(limit.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_text_stays_and_blanks_fold_to_single_spaces() {
        assert_eq!(one_line("send me the steps", 60), "send me the steps");
        assert_eq!(one_line("one\n\ntwo   three", 60), "one two three");
        assert_eq!(one_line("abcdef", 6), "abcdef");
    }

    #[test]
    fn a_long_text_is_cut_with_an_ellipsis_within_the_limit() {
        assert_eq!(one_line("abcdefg", 6), "abcde…");
        assert_eq!(one_line("ab cd efg", 6), "ab cd…");
        let cut = one_line(&"word ".repeat(40), 60);
        assert!(cut.chars().count() <= 60);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn a_cut_never_splits_a_grapheme() {
        let family = "👨‍👩‍👧‍👦";
        let text = format!("a{family}{family}{family}");
        assert_eq!(one_line(&text, 3), format!("a{family}…"));
        assert_eq!(
            one_line("e\u{301}e\u{301}e\u{301}e\u{301}", 3),
            "e\u{301}e\u{301}…"
        );
    }
}
