#![cfg(unix)]
use super::*;

#[test]
fn private_and_special_addresses_are_refused_before_connect() {
    let blocked = [
        "0.0.0.0",
        "0.1.2.3",
        "10.0.0.1",
        "10.255.255.255",
        "100.64.0.1",
        "100.127.255.255",
        "127.0.0.1",
        "127.255.1.2",
        "169.254.0.1",
        "169.254.169.254",
        "172.16.0.0",
        "172.31.255.255",
        "192.168.0.1",
        "224.0.0.1",
        "239.255.255.255",
        "255.255.255.255",
    ];
    for v4 in blocked {
        for ip in [v4.to_string(), format!("::ffff:{v4}")] {
            let addr = SocketAddr::new(ip.parse().unwrap(), 80);
            assert!(check_addresses(&[addr], false).is_err(), "{ip}");
            let target = Target::parse(&format!("http://{addr}/")).unwrap();
            assert!(target.check_host(false).is_err(), "{ip}");
        }
    }
    for ip in [
        "::",
        "::1",
        "fc00::1",
        "fdff::1",
        "fe80::1",
        "febf::1",
        "ff02::1",
        "::127.0.0.1",
        "64:ff9b::a00:1",
        "2002:a00:1::",
        "2001:0::1",
    ] {
        let addr = SocketAddr::new(ip.parse().unwrap(), 443);
        assert!(check_addresses(&[addr], false).is_err(), "{ip}");
        assert!(
            Target::parse(&format!("https://{addr}/"))
                .unwrap()
                .check_host(false)
                .is_err(),
            "{ip}"
        );
    }
}

#[test]
fn checks_all_answers_and_keeps_public_addresses() {
    let public = [
        "8.8.8.8:80",
        "100.63.255.255:80",
        "100.128.0.0:80",
        "172.15.255.255:80",
        "172.32.0.0:80",
        "[2606:4700::1111]:443",
        "[::ffff:8.8.8.8]:443",
    ]
    .map(|s| s.parse().unwrap());
    assert!(check_addresses(&public, false).is_ok());
    assert!(check_addresses(&[], false).is_err());
    assert!(check_addresses(&[public[0], "10.0.0.1:80".parse().unwrap()], false).is_err());
}

#[test]
fn normalizes_numeric_hosts_case_and_root_dots() {
    for host in [
        "127.1",
        "2130706433",
        "017700000001",
        "0177.0.0.1",
        "0x7f.1",
        "0x7f000001",
        "127.0.0.1.",
        "%31%32%37.1",
        "LOCALHOST.",
        "v.localhost.",
        "v.LoCaL.",
        "v.internal.",
        "home.arpa",
        "v.home.arpa",
    ] {
        let target = Target::parse(&format!("http://{host}/")).unwrap();
        assert!(target.check_host(false).is_err(), "{host}");
    }
    let target = Target::parse("HTTPS://Docs.Rs.?q=hello#fragment").unwrap();
    assert_eq!(target.domain(), "docs.rs");
    assert_eq!(target.url().as_str(), "https://docs.rs/?q=hello");
    assert!(target.check_host(false).is_ok());
}

#[test]
fn validates_scheme_credentials_redirects_and_ports() {
    for url in [
        "file:///etc/hosts",
        "ftp://example.com/",
        "http://user@example.com/",
        "http://:pw@example.com/",
    ] {
        assert!(Target::parse(url).is_err(), "{url}");
    }
    let base = Target::parse("https://docs.rs/folder/index").unwrap();
    for url in [
        "https://docs.rs:443/",
        "https://docs.rs:80/",
        "http://docs.rs/",
    ] {
        assert!(base.redirect(url).unwrap().check_port(false, false).is_ok());
    }
    assert_eq!(
        base.redirect("../item?q=1#fragment")
            .unwrap()
            .url()
            .as_str(),
        "https://docs.rs/item?q=1"
    );
    assert!(base
        .redirect("http://docs.rs:8080/")
        .unwrap()
        .check_port(false, true)
        .is_err());
    assert!(base
        .redirect("http://docs.rs:8080/")
        .unwrap()
        .check_port(true, false)
        .is_ok());
    assert!(base
        .redirect("http://docs.rs:0/")
        .unwrap()
        .check_port(true, true)
        .is_err());
    assert!(base.redirect("//name@docs.rs/").is_err());
    assert!(base.redirect("file:///etc/hosts").is_err());
}

#[test]
fn the_fixture_switch_only_exempts_loopback() {
    for host in ["127.0.0.1", "[::1]", "[::ffff:127.0.0.1]"] {
        let target = Target::parse(&format!("http://{host}:3000/")).unwrap();
        assert!(target.check_host(true).is_ok());
        assert!(target.check_port(false, true).is_ok());
    }
    let target = Target::parse("http://169.254.169.254:443/").unwrap();
    assert!(target.check_host(true).is_err());
}
