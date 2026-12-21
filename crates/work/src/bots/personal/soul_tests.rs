use super::soul::{diff, parse, sha256, SoulError, ASSISTANT_SOUL};

fn with(field: &str, value: &str) -> String {
    ASSISTANT_SOUL
        .lines()
        .map(|l| {
            if l.starts_with(&format!("{field}:")) {
                format!("{field}: {value}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_assistant_soul_parses() {
    let s = parse(ASSISTANT_SOUL, &[]).expect("soul");
    assert_eq!(s.name, "Assistant");
    assert_eq!(s.role, "Personal assistant");
    assert_eq!(s.languages, vec!["en"]);
    assert_eq!(s.tone, vec!["calm", "practical"]);
    assert_eq!(s.avatar.as_deref(), Some("glyph:owl"));
    assert_eq!(s.colour, "teal");
    assert!(s.body.starts_with("## Who I am"));
}

#[test]
fn reserved_names_are_refused_including_machines() {
    assert_eq!(
        parse(&with("name", "Notchling"), &[]),
        Err(SoulError::Reserved)
    );
    assert_eq!(parse(&with("name", "inbox"), &[]), Err(SoulError::Reserved));
    assert_eq!(
        parse(&with("name", "m1"), &["M1".to_string()]),
        Err(SoulError::Reserved)
    );
    assert_eq!(
        parse(&with("name", "Mai"), &["M1".to_string()]).map(|s| s.name),
        Ok("Mai".into())
    );
}

#[test]
fn field_limits_are_checked() {
    assert_eq!(
        parse(&with("name", &"x".repeat(25)), &[]),
        Err(SoulError::Name)
    );
    assert_eq!(
        parse(&with("role", &"x".repeat(81)), &[]),
        Err(SoulError::Role)
    );
    assert_eq!(
        parse(&with("tone", "[a, b, c, d, e]"), &[]),
        Err(SoulError::Tone)
    );
    assert_eq!(
        parse(&with("languages", "[]"), &[]),
        Err(SoulError::Language)
    );
    assert_eq!(
        parse(&with("languages", "[english]"), &[]),
        Err(SoulError::Language)
    );
    assert_eq!(
        parse(&with("languages", "[vi, en-GB]"), &[]).map(|s| s.languages.len()),
        Ok(2)
    );
    assert_eq!(
        parse(&with("colour", "chartreuse"), &[]),
        Err(SoulError::Colour)
    );
    assert_eq!(
        parse(&with("avatar", "/etc/passwd"), &[]),
        Err(SoulError::Avatar)
    );
    assert_eq!(
        parse(&with("avatar", "soul/avatar.png"), &[]),
        Err(SoulError::Avatar)
    );
    assert_eq!(
        parse(
            &ASSISTANT_SOUL.replace("colour: teal", "colour: teal\nmood: x"),
            &[]
        ),
        Err(SoulError::FrontMatter)
    );
}

#[test]
fn the_body_cap_and_the_file_cap_hold() {
    let long = format!("{ASSISTANT_SOUL}\n{}", "a".repeat(8001));
    assert_eq!(parse(&long, &[]), Err(SoulError::TooLarge));
    let near = format!("{ASSISTANT_SOUL}\n{}", "\u{1F600}".repeat(5_000));
    assert!(parse(&near, &[]).is_ok());
    let huge = format!("{ASSISTANT_SOUL}\n{}", "\u{1F600}".repeat(6_100));
    assert!(huge.chars().count() < 8_000);
    assert_eq!(parse(&huge, &[]), Err(SoulError::TooLarge));
}

#[test]
fn hidden_characters_links_html_and_secrets_are_refused() {
    let rtl = format!("{ASSISTANT_SOUL}\nhello \u{202E}dlrow\n");
    assert_eq!(parse(&rtl, &[]), Err(SoulError::Hidden));
    let zw = format!("{ASSISTANT_SOUL}\nhi\u{200B}there\n");
    assert_eq!(parse(&zw, &[]), Err(SoulError::Hidden));
    let link = format!("{ASSISTANT_SOUL}\nSee https://example.com\n");
    assert_eq!(parse(&link, &[]), Err(SoulError::Link));
    let md = format!("{ASSISTANT_SOUL}\nSee [here](x)\n");
    assert_eq!(parse(&md, &[]), Err(SoulError::Link));
    let html = format!("{ASSISTANT_SOUL}\n<script>x</script>\n");
    assert_eq!(parse(&html, &[]), Err(SoulError::Html));
    let secret = format!(
        "{ASSISTANT_SOUL}\nkey ghp_{}\n",
        "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8"
    );
    assert_eq!(parse(&secret, &[]), Err(SoulError::Secret));
    assert!(parse(&format!("{ASSISTANT_SOUL}\n2 < 3 and 4 > 1\n"), &[]).is_ok());
}

#[test]
fn a_soul_refuses_the_same_hidden_characters_as_a_skill_and_keeps_emoji() {
    for c in ['\u{2028}', '\u{FE00}', '\u{3164}', '\u{E0101}'] {
        let text = format!("{ASSISTANT_SOUL}\nhi{c}there\n");
        assert_eq!(parse(&text, &[]), Err(SoulError::Hidden), "{c:?}");
    }
    let emoji = format!("{ASSISTANT_SOUL}\nCareful \u{26A0}\u{FE0F} done \u{2714}\u{FE0E}\n");
    assert!(parse(&emoji, &[]).is_ok());
}

#[test]
fn the_hash_covers_text_and_avatar() {
    let a = sha256(ASSISTANT_SOUL, None);
    assert_eq!(a, sha256(ASSISTANT_SOUL, None));
    assert_ne!(a, sha256(ASSISTANT_SOUL, Some(b"png")));
    assert_ne!(a, sha256(&with("colour", "blue"), None));
    assert_eq!(a.len(), 64);
}

#[test]
fn the_diff_names_only_the_fields_that_changed() {
    let old = parse(ASSISTANT_SOUL, &[]).expect("old");
    assert!(diff(&old, &old).is_empty());
    let new = parse(&with("colour", "blue"), &[]).expect("new");
    let d = diff(&old, &new);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].0, "colour");
    assert_eq!(d[0].2, "blue");
}
