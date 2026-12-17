use super::features::{parse, MAX_TEXT};
use super::features_draft::{
    draft, draft_texts, from_feature_map, from_readme, plain, route_of, slugify,
};
use super::files::{DiskFiles, MemFiles};
use std::path::Path;

type DraftCase<'a> = (
    Vec<(&'a str, &'a str)>,
    Option<(&'a str, &'a str)>,
    &'a Vec<String>,
);

fn ids(features: &[super::features::Feature]) -> Vec<&str> {
    features.iter().map(|f| f.id.as_str()).collect()
}

#[test]
fn slugs_and_plain_text() {
    assert_eq!(
        slugify("Sessions and jobs").as_deref(),
        Some("sessions-and-jobs")
    );
    assert_eq!(slugify("  Mac app!  ").as_deref(), Some("mac-app"));
    assert_eq!(slugify("/"), None);
    assert_eq!(slugify("ÄÖ"), None);
    assert!(slugify(&"a".repeat(100)).is_some_and(|s| s.len() <= 64));
    assert_eq!(plain("[Search](docs/search.md) `x`"), "Search x");
    assert_eq!(plain("**Bold** text"), "Bold text");
    assert_eq!(plain("a [b] c"), "a [b] c");
}

#[test]
fn routes_from_web_frameworks() {
    assert_eq!(route_of("web/app/page.tsx").as_deref(), Some("/"));
    assert_eq!(
        route_of("app/(shop)/cart/page.tsx").as_deref(),
        Some("/cart")
    );
    assert_eq!(
        route_of("app/@modal/login/page.js").as_deref(),
        Some("/login")
    );
    assert_eq!(route_of("pages/index.tsx").as_deref(), Some("/"));
    assert_eq!(
        route_of("pages/blog/[slug].tsx").as_deref(),
        Some("/blog/[slug]")
    );
    assert_eq!(route_of("pages/_app.tsx"), None);
    assert_eq!(route_of("pages/api/hello.ts"), None);
    assert_eq!(
        route_of("src/routes/about/+page.svelte").as_deref(),
        Some("/about")
    );
    assert_eq!(route_of("src/main.rs"), None);
    assert_eq!(route_of("docs/pages/notes.md"), None);
}

#[test]
fn a_feature_map_table_gives_one_feature_per_row() {
    let map = "| Area | Surfaces | Commands |\n| --- | --- | --- |\n| Chat | Mac app, phone | `app chat` |\n| | x | y |\n\nnot a table\n| Lone | row |\n";
    let found = from_feature_map(map);
    assert_eq!(ids(&found), ["chat"]);
    assert_eq!(found[0].surfaces, ["mac-app", "phone"]);
    assert_eq!(found[0].entry_points, ["app chat"]);
    assert_eq!(found[0].journeys.len(), 1);
}

#[test]
fn a_readme_features_section_gives_features() {
    let readme = "# App\n\n## Features\n\n- **Fast**: quick.\n- Offline mode - works offline\n\n## Usage\n\n- run it\n";
    assert_eq!(ids(&from_readme(readme)), ["fast", "offline-mode"]);
    assert!(from_readme("# App\n\n- nothing\n").is_empty());
}

#[test]
fn the_draft_of_a_fixture_repo_is_a_valid_file() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks/walkthroughs/repo");
    let found = draft(&DiskFiles::new(&root));
    assert_eq!(
        ids(&found.file.features),
        [
            "sessions-and-jobs",
            "search",
            "checkout",
            "wish-lists",
            "gift-cards",
            "order-history",
            "route",
            "route-about",
            "route-settings",
        ]
    );
    assert_eq!(
        found.sources,
        ["docs/feature-map.md", "README.md", "routes"]
    );
    let sessions = &found.file.features[0];
    assert_eq!(sessions.surfaces, ["mac-app", "cli"]);
    assert_eq!(sessions.entry_points, ["shop sessions list", "shop jobs"]);
    assert_eq!(found.file.features[1].entry_points, ["Search field"]);
    assert_eq!(found.file.features[6].surfaces, ["web"]);
    let reparsed = parse(&found.file.to_bytes()).expect("the draft is valid");
    assert_eq!(reparsed, found.file);
    assert_eq!(found, draft(&DiskFiles::new(&root)));
}

#[test]
fn an_empty_project_drafts_an_empty_file_that_is_not_valid() {
    let found = draft(&MemFiles::new(&[("src/main.rs", "fn main() {}")]));
    assert!(found.file.features.is_empty());
    assert!(found.sources.is_empty());
    assert!(parse(&found.file.to_bytes()).is_err());
}

#[test]
fn an_over_long_route_is_left_out_of_the_draft() {
    let paths: Vec<String> = vec![
        format!("app/{}/page.tsx", "a".repeat(250)),
        "app/page.tsx".to_string(),
        "app/ok/page.tsx".to_string(),
    ];
    let found = draft_texts(&[], None, &paths);
    assert_eq!(ids(&found.file.features), ["route", "route-ok"]);
    assert!(found
        .file
        .features
        .iter()
        .flat_map(|f| &f.entry_points)
        .all(|e| e.chars().count() <= MAX_TEXT));
    assert!(parse(&found.file.to_bytes()).is_ok());
}

#[test]
fn clashing_ids_get_a_number() {
    let readme = "# App\n\n## Features\n\n- Search\n- Search!\n- SEARCH?\n";
    let found = draft_texts(&[], Some(("README.md", readme)), &[]);
    assert_eq!(
        ids(&found.file.features),
        ["search", "search-2", "search-3"]
    );
    let long = "a".repeat(70);
    let readme = format!("# App\n\n## Features\n\n- {long}\n- {long}!\n");
    let found = draft_texts(&[], Some(("README.md", readme.as_str())), &[]);
    assert_eq!(found.file.features[1].id, format!("{}-2", "a".repeat(62)));
    assert!(parse(&found.file.to_bytes()).is_ok());
}

#[test]
fn every_draft_round_trips_through_the_parser() {
    let long = "Long ".repeat(80);
    let readme = format!(
        "# App\n\n## Features\n\n- Search\n- Search!\n- SEARCH?\n- {long}\n- Tab\there\u{7}bell\n- Ünïcode café\n- ---\n- 123\n- .dot\n- [Link](x.md) `code` **bold**\n\n### Sub heading\n\n```\n- fenced\n```\n"
    );
    let map = "| Area | Surfaces | Entry |\n| --- | --- | --- |\n| Chat | Mac app, ÄÖ, ***, phone | `a`, `b` |\n| Chat! | x | y |\n| Search | web | |\n";
    let paths: Vec<String> = [
        "app/page.tsx",
        "app/[id]/page.tsx",
        "pages/über.tsx",
        "src/routes/+page.svelte",
        "pages/a\u{1}b.tsx",
    ]
    .iter()
    .map(|p| p.to_string())
    .collect();
    let none: Vec<String> = Vec::new();
    let cases: [DraftCase; 4] = [
        (
            vec![("docs/feature-map.md", map)],
            Some(("README.md", readme.as_str())),
            &paths,
        ),
        (Vec::new(), Some(("README.md", readme.as_str())), &none),
        (vec![("FEATURES.md", map)], None, &none),
        (Vec::new(), None, &paths),
    ];
    for (maps, readme, paths) in cases {
        let found = draft_texts(&maps, readme, paths);
        assert!(!found.file.features.is_empty());
        let reparsed =
            parse(&found.file.to_bytes()).unwrap_or_else(|e| panic!("{e}: {:?}", found.file));
        assert_eq!(reparsed, found.file);
    }
}

#[test]
fn hidden_characters_never_reach_the_draft() {
    let readme =
        "# App\n\n## Features\n\n- Zero\u{200B}width\n- Nbsp\u{00A0}space\n- \u{202E}Flipped\n";
    let paths = vec!["app/a\u{200B}b/page.tsx".to_string()];
    let found = draft_texts(&[], Some(("README.md", readme)), &paths);
    let titles: Vec<&str> = found
        .file
        .features
        .iter()
        .map(|f| f.title.as_str())
        .collect();
    assert_eq!(titles, ["Zero width", "Nbsp space", "Flipped"]);
    assert!(parse(&found.file.to_bytes()).is_ok());
}

#[test]
fn the_draft_is_bounded() {
    let mut map = String::from("| Area |\n| --- |\n");
    for i in 0..500 {
        map.push_str(&format!("| Feature {i} |\n"));
    }
    let found = draft_texts(&[("FEATURES.md", map.as_str())], None, &[]);
    assert_eq!(found.file.features.len(), super::features::MAX_FEATURES);
    assert!(parse(&found.file.to_bytes()).is_ok());
}
