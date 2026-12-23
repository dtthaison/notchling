use std::future::Future;
use std::io::Write;
use std::path::PathBuf;
use std::pin::pin;
use std::process::{Command, Stdio};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use image::RgbaImage;
use notchling_app::chat::image_fit::{vector, Fit, Room};
use notchling_app::chat::svg_helper::{Helper, Refusal, CRASHED, FLAG, LATE};
use notchling_app::memory_cap::OVER;

const APP: &str = env!("CARGO_BIN_EXE_notchling-app");

const PATIENT: Duration = Duration::from_secs(60);

fn wide() -> Room {
    Room::new(20_000.0, 20_000.0, 2.0, Fit::Contain)
}

fn helper(deadline: Duration) -> Helper {
    Helper::new(PathBuf::from(APP), Vec::new(), deadline)
}

fn draw(helper: &Helper, bytes: &[u8], room: Room) -> Result<RgbaImage, Refusal> {
    let drawing = pin!(helper.draw(|| Some(bytes.to_vec()), room));
    match drawing.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(drawn) => drawn,
        Poll::Pending => panic!("no turn was free"),
    }
}

fn started_once() {
    draw(&helper(PATIENT), &svg(4, ""), wide()).expect("a new build starts slowly once");
}

fn svg(side: u32, inside: &str) -> Vec<u8> {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
         width='{side}' height='{side}'>{inside}</svg>"
    )
    .into_bytes()
}

fn nested(open: &str, inside: &str, depth: usize) -> String {
    format!("{}{inside}{}", open.repeat(depth), "</g>".repeat(depth))
}

fn too_deep() -> Vec<u8> {
    svg(4, &nested("<g>", "", 1_000_000))
}

fn too_hungry() -> Vec<u8> {
    let inside = "<rect width='100%' height='100%'/><rect width='1' height='1'/>";
    svg(2000, &nested("<g opacity='0.5'>", inside, 100))
}

fn endless() -> Vec<u8> {
    svg(
        2000,
        "<filter id='f' x='0' y='0' width='1' height='1'>\
         <feMorphology operator='dilate' radius='2000'/></filter>\
         <rect width='100%' height='100%' filter='url(#f)'/>",
    )
}

#[test]
fn a_drawing_that_needs_a_too_deep_stack_ends_only_the_helper() {
    let drawn = draw(&helper(PATIENT), &too_deep(), wide());
    if cfg!(unix) {
        assert_eq!(drawn.err(), Some(Refusal::Ended(Some(CRASHED))));
    } else {
        assert!(matches!(drawn, Err(Refusal::Ended(_))), "{drawn:?}");
    }
}

#[test]
fn a_drawing_that_needs_too_much_memory_ends_at_the_cap() {
    let drawn = draw(&helper(PATIENT), &too_hungry(), wide());
    assert_eq!(drawn.err(), Some(Refusal::Ended(Some(OVER))));
}

#[test]
fn a_drawing_that_never_ends_is_stopped_at_the_deadline() {
    started_once();
    let began = Instant::now();
    let drawn = draw(&helper(Duration::from_secs(1)), &endless(), wide());
    assert_eq!(drawn.err(), Some(Refusal::Late));
    assert!(began.elapsed() < PATIENT / 2, "{:?}", began.elapsed());
}

#[test]
fn a_helper_nobody_waits_for_ends_by_itself() {
    let mut child = Command::new(APP)
        .args([FLAG, "4000", "4000", "contain", "2000"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("started");
    let mut to = child.stdin.take().expect("piped");
    let bytes = endless();
    to.write_all(&(bytes.len() as u64).to_le_bytes())
        .expect("sent");
    to.write_all(&bytes).expect("sent");
    let by = Instant::now() + PATIENT;
    loop {
        if let Some(status) = child.try_wait().expect("asked") {
            assert_eq!(status.code(), Some(LATE));
            break;
        }
        if Instant::now() > by {
            child.kill().ok();
            child.wait().ok();
            panic!("the helper is still drawing");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

const FIGMA: &str =
    "<g clip-path='url(#c)'><rect width='240' height='160' rx='12' fill='url(#g)'/>\
    <g filter='url(#s)'><circle cx='80' cy='80' r='40' fill='#fff'/></g>\
    <mask id='m' maskUnits='userSpaceOnUse' x='0' y='0' width='240' height='160'>\
    <rect width='240' height='160' fill='white'/></mask>\
    <g mask='url(#m)' opacity='0.8'><path d='M140 40h60v80h-60z' fill='#0d99ff'/></g></g>\
    <defs><linearGradient id='g' x1='0' y1='0' x2='240' y2='160' gradientUnits='userSpaceOnUse'>\
    <stop stop-color='#f24e1e'/><stop offset='1' stop-color='#a259ff'/></linearGradient>\
    <filter id='s' x='20' y='24' width='120' height='120' filterUnits='userSpaceOnUse'>\
    <feFlood flood-opacity='0' result='b'/><feColorMatrix in='SourceAlpha' type='matrix' \
    values='0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 127 0' result='a'/><feOffset dy='4'/>\
    <feGaussianBlur stdDeviation='8'/><feBlend in2='b' result='d'/>\
    <feBlend in='SourceGraphic' in2='d'/></filter>\
    <clipPath id='c'><rect width='240' height='160'/></clipPath></defs>";

const INKSCAPE: &str = "<defs><pattern id='p' width='10' height='10' patternUnits='userSpaceOnUse'>\
    <circle cx='5' cy='5' r='3' style='fill:#333333'/></pattern>\
    <marker id='a' orient='auto' refX='0' refY='0' style='overflow:visible'>\
    <path d='M0,0 -10,5 -10,-5Z'/></marker></defs>\
    <g id='layer1' transform='translate(4,4)'>\
    <rect style='fill:url(#p);stroke:#000000;stroke-width:0.26' width='200' height='100'/>\
    <path style='fill:none;stroke:#ff0000;stroke-width:2;marker-end:url(#a)' d='M 10,150 C 60,90 120,200 200,140'/>\
    <text style='font-size:18px;font-family:sans-serif' x='10' y='130'><tspan x='10' y='130'>Layer 1</tspan></text></g>";

const ILLUSTRATOR: &str = "<style type='text/css'>.st0{fill:#2D9CDB;}.st1{fill:none;stroke:#27AE60;stroke-width:4;}</style>\
    <symbol id='k' viewBox='0 0 20 20'><polygon class='st0' points='10,0 20,20 0,20'/></symbol>\
    <use xlink:href='#k' width='80' height='80' x='20' y='20'/>\
    <path class='st1' d='M20,140c40-60,80,60,120,0s60-20,80,0'/>\
    <image width='2' height='2' transform='matrix(20 0 0 20 150 30)' \
    xlink:href='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEklEQVR4nGP4z8DwHwyBNBgAAEnICff5q2jLAAAAAElFTkSuQmCC'/>";

#[test]
fn a_normal_export_is_drawn_as_it_is_in_this_process() {
    started_once();
    for (tool, inside) in [
        ("figma", FIGMA),
        ("inkscape", INKSCAPE),
        ("illustrator", ILLUSTRATOR),
    ] {
        let bytes = svg(240, inside);
        for room in [wide(), Room::new(64.0, 64.0, 2.0, Fit::Cover)] {
            let here = Instant::now();
            let expected = vector(&bytes, room).expect("drawn here");
            let here = here.elapsed();
            let there = Instant::now();
            let drawn = draw(&helper(PATIENT), &bytes, room).expect("drawn by the helper");
            println!(
                "{tool} {}x{}: helper {:?}, here {here:?}",
                drawn.width(),
                drawn.height(),
                there.elapsed()
            );
            assert_eq!(drawn.dimensions(), expected.dimensions(), "{tool}");
            assert!(drawn == expected, "{tool} looks different");
            assert!(drawn.pixels().any(|pixel| pixel.0[3] > 0), "{tool}");
        }
    }
}

#[test]
fn a_file_that_is_no_picture_is_refused_by_the_helper() {
    let drawn = draw(&helper(PATIENT), b"hello", wide());
    assert_eq!(drawn.err(), Some(Refusal::Ended(Some(1))));
}

#[cfg(unix)]
#[test]
fn a_helper_that_dies_or_stalls_gives_no_picture() {
    let stand_in = |script: &str, deadline| {
        let args = vec!["-c".into(), script.into()];
        Helper::new("/bin/sh".into(), args, deadline)
    };
    let half = "printf '\\010\\0\\0\\0\\010\\0\\0\\0half'";
    let ended = |script: &str| draw(&stand_in(script, PATIENT), &svg(4, ""), wide()).err();
    assert_eq!(ended(half), Some(Refusal::Answer));
    assert_eq!(
        ended(&format!("{half}; exit 9")),
        Some(Refusal::Ended(Some(9)))
    );
    assert_eq!(
        ended(&format!("{half}; kill -9 $$")),
        Some(Refusal::Ended(None))
    );
}

#[cfg(unix)]
#[test]
fn a_late_helper_is_ended_and_reaped() {
    let written = std::env::temp_dir().join(format!("nl-svg-late-{}", std::process::id()));
    std::fs::remove_file(&written).ok();
    let script = format!("echo $$ > '{}'; exec sleep 60", written.display());
    let args = vec!["-c".into(), script.into()];
    let silent = Helper::new("/bin/sh".into(), args, Duration::from_secs(5));
    let began = Instant::now();
    assert_eq!(
        draw(&silent, &svg(4, ""), wide()).err(),
        Some(Refusal::Late)
    );
    assert!(began.elapsed() < PATIENT / 2, "{:?}", began.elapsed());
    let pid: libc::pid_t = std::fs::read_to_string(&written)
        .expect("the helper said who it is")
        .trim()
        .parse()
        .expect("a process id");
    // SAFETY: signal 0 sends nothing and only asks whether the process is still there.
    let there = unsafe { libc::kill(pid, 0) };
    assert_eq!(there, -1, "the helper {pid} is still there");
    std::fs::remove_file(&written).ok();
}
