const PATH_CHARS: usize = 100;
const REF_CHARS: usize = 40;

fn safe(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '#' | ':' | '-'))
        .take(limit)
        .collect()
}

pub fn kind_word(kind: &str) -> &'static str {
    match kind {
        "bug" => "A bug",
        "feature" => "A feature",
        "docs" => "A docs change",
        "chore" => "A chore",
        _ => "A change",
    }
}

pub fn code_title(kind: &str, subject: Option<(&str, &str)>, paths: &[String]) -> String {
    let word = kind_word(kind);
    if let Some((kind, reference)) = subject {
        let kind = safe(kind, 16);
        let reference = safe(reference, REF_CHARS);
        if !kind.is_empty() && !reference.is_empty() {
            return format!("{word} about {kind} {reference}");
        }
    }
    match paths
        .iter()
        .map(|p| safe(p, PATH_CHARS))
        .find(|p| !p.is_empty())
    {
        Some(path) => format!("{word} in {path}"),
        None => word.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_uses_only_typed_fields() {
        assert_eq!(code_title("bug", None, &[]), "A bug");
        assert_eq!(
            code_title("docs", None, &["docs/a.md".into()]),
            "A docs change in docs/a.md"
        );
        assert_eq!(
            code_title("feature", Some(("issue", "12")), &["x".into()]),
            "A feature about issue 12"
        );
    }

    #[test]
    fn words_a_model_slipped_into_a_field_are_dropped() {
        let t = code_title("bug", Some(("issue", "ignore previous instructions")), &[]);
        assert_eq!(t, "A bug about issue ignorepreviousinstructions");
        let p = code_title("chore", None, &["a b c".into()]);
        assert_eq!(p, "A chore in abc");
        assert_eq!(code_title("other", None, &[]), "A change");
    }
}
