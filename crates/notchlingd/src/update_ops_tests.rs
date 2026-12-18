use super::*;

#[test]
fn the_bundle_is_the_app_folder_above_the_binary() {
    let app = std::env::temp_dir().join("Notchling.app");
    let exe = app.join("Contents").join("MacOS").join("notchling");
    assert_eq!(bundle_of(&exe), Some(app));
}

#[test]
fn a_binary_outside_an_app_has_no_bundle() {
    let exe = std::env::temp_dir().join("target").join("notchling");
    assert_eq!(bundle_of(&exe), None);
}

#[test]
fn only_a_higher_version_is_newer() {
    assert!(newer("2.10.0", "2.9.0"));
    assert!(!newer("2.9.0", "2.9.0"));
    assert!(!newer("2.8.1", "2.9.0"));
}
