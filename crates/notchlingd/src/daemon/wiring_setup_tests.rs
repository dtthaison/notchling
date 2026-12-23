use super::bridge_listen;
use crate::daemon::BridgeListen;
use std::ffi::OsStr;

const USUAL: (u16, u16) = (1000, 1001);

#[test]
fn only_any_from_a_cargo_build_over_a_data_root_moves_the_bridge_to_loopback() {
    let any = BridgeListen {
        lan: 0,
        tunnel: 0,
        loopback_only: true,
    };
    let usual = BridgeListen {
        lan: USUAL.0,
        tunnel: USUAL.1,
        loopback_only: false,
    };
    for value in [
        None,
        Some(""),
        Some("ANY"),
        Some("any "),
        Some("0,0"),
        Some("any"),
    ] {
        for dev_build in [false, true] {
            for fixture in [false, true] {
                let asked = value == Some("any") && dev_build && fixture;
                assert_eq!(
                    bridge_listen(value.map(OsStr::new), dev_build, fixture, USUAL),
                    if asked { any } else { usual },
                    "{value:?}, dev build {dev_build}, data root {fixture}"
                );
            }
        }
    }
}

#[test]
fn ports_given_in_code_stay_as_they_are() {
    assert_eq!(
        bridge_listen(None, true, true, (0, 0)),
        BridgeListen::from((0, 0))
    );
    assert!(!BridgeListen::from((0, 0)).loopback_only);
}
