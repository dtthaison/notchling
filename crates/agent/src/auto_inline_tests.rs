use super::*;

const NAME: &str = "Ảnh chụp 2026-12-22 at 9.41.07\u{202f}PM.png";

fn picture_run() -> Run {
    let mut run = Run::new(&[NAME]);
    run.offline();
    run.permissions.observe(NAME);
    run
}

fn session(folder: &str) -> Vec<(String, bool)> {
    let size = format!("\nfrom PIL import Image\nim = Image.open('{NAME}')\nprint(im.size)\n");
    vec![
        ("ls -la".into(), false),
        (format!("cd \"{folder}\" && ls 2>/dev/null"), false),
        (
            format!("cd \"{folder}\" && which magick convert python3; python3 -c \"import PIL; print(PIL.__version__)\" 2>&1"),
            false,
        ),
        (format!("cd \"{folder}\" && python3 -c \"{size}\""), false),
        (format!("which sips; sips --getProperty pixelWidth \"{folder}/{NAME}\""), false),
        (format!("python3 << 'EOF'{size}EOF"), false),
        (
            format!("cd /tmp && python3 << 'EOF' 2>&1 | head -40\nfrom PIL import Image, ImageOps\nimport os\nsrc = \"{folder}/{NAME}\"\nim = ImageOps.exif_transpose(Image.open(src))\nw, h = im.size\nim.crop((0, h // 2, w, h)).save('/tmp/crop.png')\nprint(os.path.getsize('/tmp/crop.png'))\nEOF"),
            false,
        ),
        (
            format!("cd \"{folder}\" && python3 - <<'PY'\nimport json, os\nfor name in sorted(os.listdir('.')):\n    if name.endswith('.png'):\n        print(json.dumps(name, ensure_ascii=False))\nPY\nls"),
            false,
        ),
        ("node -e 'const fs = require(\"fs\"); console.log(fs.readdirSync(\".\").length)'".into(), false),
        ("pip3 install --user pillow".into(), false),
        ("osascript -e 'tell application \"Finder\" to activate'".into(), false),
        ("sudo ls".into(), true),
    ]
}

#[test]
fn the_shapes_of_a_picture_session_reach_the_reviewer() {
    let mut run = picture_run();
    let folder = run
        .folder
        .path()
        .canonicalize()
        .unwrap()
        .display()
        .to_string();
    let calls = session(&folder);
    for (command, asks) in &calls {
        let held = run.shell(true, command);
        assert_eq!(held.is_some(), *asks, "{command}: {held:?}");
    }
    let asked = calls.iter().filter(|(_, asks)| *asks).count();
    assert_eq!(run.asked.count(), asked);
    let inline = run.reviewer.inline().iter().filter(|seen| **seen).count();
    assert_eq!(inline, 7);
}

#[test]
fn inline_code_asks_outside_the_offline_sandbox() {
    let code = "python3 -c 'print(1)'";
    for (sandboxed, offline) in [(true, false), (false, true), (false, false)] {
        let mut run = Run::new(&[]);
        if offline {
            run.offline();
        }
        let held = run.shell(sandboxed, code).unwrap();
        assert!(
            held.contains("runs code given on the command line"),
            "{held}"
        );
        assert_eq!(run.asked.count(), 1);
    }
}

#[test]
fn an_allow_rule_does_not_skip_the_reviewer_for_inline_code() {
    let mut run = Run::new(&[]);
    let mut flags = crate::rules::Lists::default();
    flags.allow.push("Bash(python3 *)".into());
    run.rules(flags);
    run.offline();
    assert_eq!(run.shell(true, "python3 -c 'print(1)'"), None);
    assert_eq!(run.reviewer.inline(), [true]);
}

#[test]
fn inline_code_asks_when_no_reviewer_can_read_it() {
    let mut run = Run::new(&[]);
    run.permissions = Permissions::new(Mode::Auto, Some(run.asked.clone()));
    let folder = run.folder.path().to_path_buf();
    run.permissions.set_folder(folder);
    run.offline();
    let code = "python3 -c 'print(1)'";
    assert_eq!(run.shell(true, code).as_deref(), Some(NO_REVIEWER));
    let mut run = Run::new(&[]);
    run.offline();
    run.permissions.restore_reviewer_spent(DEFAULT_CAP, 0);
    assert_eq!(run.shell(true, code), Some(capped(DEFAULT_CAP)));
    let mut run = Run::new(&[]);
    run.offline();
    let long = format!("python3 -c 'print(1){}'", " ".repeat(INPUT_MAX));
    assert_eq!(run.shell(true, &long).as_deref(), Some(TOO_LONG));
    assert_eq!(run.reviewer.inline(), [false; 0]);
}

#[test]
fn another_reason_to_ask_on_the_same_line_still_asks() {
    let mut run = Run::new(&["written-here.sh", "never-committed.sh"]);
    let mut flags = crate::rules::Lists::default();
    flags.ask.push("Bash(python3 -c 'print(2)')".into());
    run.rules(flags);
    run.offline();
    let written = run.folder.path().join("written-here.sh");
    run.permissions.wrote(&written);
    let code = "python3 -c 'print(1)'";
    for command in [
        format!("{code}; rm -rf src"),
        format!("{code} && sudo ls"),
        format!("{code}; cat .env"),
        format!("{code} > .claude/settings.json"),
        "python3 -c 'print(2)'".to_string(),
        "python3 -c 'print(open(\".env\").read())'".to_string(),
    ] {
        assert!(run.shell(true, &command).is_some(), "{command}");
    }
    assert_eq!(run.reviewer.inline(), [false; 0]);
    for (command, files) in [
        (format!("{code}; rm -rf build"), 0),
        (format!("{code}; sh written-here.sh"), 1),
        (format!("{code}; sh never-committed.sh 2>/dev/null"), 1),
        (format!("{code} > out.txt"), 0),
        (format!("{code} &"), 0),
    ] {
        assert_eq!(run.shell(true, &command), None, "{command}");
        let shown = run.reviewer.each(|seen| seen.files.len());
        assert_eq!(shown.last(), Some(&files), "{command}");
    }
    assert_eq!(run.reviewer.inline(), [true; 5]);
}

#[test]
fn inline_code_is_reviewed_in_a_session_too_full_to_track() {
    let mut run = Run::new(&[]);
    run.offline();
    let words: String = (0..1_000_100).map(|n| format!("{n:012} ")).collect();
    run.permissions.observe(&words);
    assert!(run.permissions.saturated_news());
    assert_eq!(run.shell(true, "python3 -c 'print(1)'"), None);
    assert_eq!(run.reviewer.inline(), [true]);
    assert_eq!(run.reviewer.quoted(), [true]);
    assert!(run.shell(false, "python3 -c 'print(1)'").is_some());
}
