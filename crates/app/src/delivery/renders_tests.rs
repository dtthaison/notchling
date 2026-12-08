use super::model::{Base, Health, Load, Preview, Saved};
use super::renders::{model, shown, Shown, VIEWS};

#[test]
fn every_fixture_name_is_known_and_its_model_is_ready() {
    for spec in VIEWS {
        let which = shown(spec.name).expect(spec.name);
        let m = model(which);
        assert_eq!(m.load, Load::Ready, "{}", spec.name);
        assert_eq!(m.project.as_deref(), Some("octo/hello"));
        assert_eq!(m.projects.len(), 2);
    }
    assert_eq!(shown("settings-organizations"), None);
}

#[test]
fn the_fixtures_show_the_states_their_names_promise() {
    let rules = model(Shown::Rules);
    assert_eq!(rules.base, Base::Valid);
    assert!(matches!(&rules.preview, Preview::Ready(lines) if lines.len() == 4));
    assert!(matches!(rules.health, Health::Ready(_)));
    assert!(rules.can_save());
    let adopt = model(Shown::Adopt);
    assert!(adopt.can_adopt());
    assert!(!adopt.can_save());
    let opened = model(Shown::Opened);
    assert!(matches!(opened.saved, Saved::Opened { number: 214, .. }));
    let refused = model(Shown::Refused);
    assert!(refused.is_bad("size.t1Files"));
    assert!(matches!(refused.preview, Preview::Failed(_)));
    assert!(!refused.can_save());
}
