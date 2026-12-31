const SOURCES: [(&str, &str); 5] = [
    ("review.rs", include_str!("review.rs")),
    ("review_in_parts.rs", include_str!("review_in_parts.rs")),
    ("review_notes.rs", include_str!("review_notes.rs")),
    ("review_retry.rs", include_str!("review_retry.rs")),
    ("review_real.rs", include_str!("review_real.rs")),
];

const DELEGATE_MARK: &str = "can't run now";

fn literals(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .flat_map(|line| line.split('"').skip(1).step_by(2))
}

fn is_word(token: &str) -> bool {
    let bare = token.trim_matches(['.', ',', ':', ';', '(', ')']);
    !bare.is_empty() && bare.chars().all(|c| c.is_alphabetic() || c == '\'')
}

fn reads_as_words(literal: &str) -> bool {
    let sentence =
        literal.ends_with('.') && literal.starts_with(|c: char| c.is_uppercase() || c == '#');
    sentence || literal.split_whitespace().filter(|t| is_word(t)).count() >= 3
}

#[test]
fn the_reviewers_run_notes_take_their_words_from_the_locale_files() {
    let found: Vec<String> = SOURCES
        .iter()
        .flat_map(|(name, source)| {
            literals(source)
                .filter(|literal| reads_as_words(literal) && *literal != DELEGATE_MARK)
                .map(move |literal| format!("{name}: {literal}"))
        })
        .collect();
    assert!(found.is_empty(), "{found:#?}");
}
