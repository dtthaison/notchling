#![cfg(target_os = "macos")]

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use notchling_app::views::ViewSpec;

const DEADLINE: Duration = Duration::from_secs(60);

fn run(command: &mut Command, name: &str) -> (ExitStatus, String) {
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run notchling-app");
    let mut pipe = child.stderr.take().expect("a stderr pipe");
    let said = thread::spawn(move || {
        let mut said = Vec::new();
        pipe.read_to_end(&mut said).ok();
        String::from_utf8_lossy(&said).into_owned()
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for notchling-app") {
            break status;
        }
        if started.elapsed() > DEADLINE {
            child.kill().ok();
            child.wait().ok();
            panic!("{name}: no render within {DEADLINE:?}");
        }
        thread::sleep(Duration::from_millis(50));
    };
    (status, said.join().expect("read stderr"))
}

#[test]
#[ignore = "opens a window per view and captures it; needs a window server"]
fn renders_the_bots_views() {
    let views: Vec<&ViewSpec> = notchling_app::bots::renders::VIEWS
        .iter()
        .chain(notchling_app::bots::renders_assistant::VIEWS.iter())
        .chain(notchling_app::bots::renders_work::VIEWS.iter())
        .chain(notchling_app::bots::renders_build::VIEWS.iter())
        .collect();
    for spec in views {
        let out = std::env::temp_dir().join(format!(
            "notchling-{}-{}.png",
            spec.name,
            std::process::id()
        ));
        let mut render = Command::new(env!("CARGO_BIN_EXE_notchling-app"));
        render.args(["--render", spec.name, "--out"]).arg(&out);
        let (status, said) = run(&mut render, spec.name);
        assert!(
            status.success(),
            "{}: exit {:?}\nstderr: {said}",
            spec.name,
            status.code()
        );
        let decoder = png::Decoder::new(File::open(&out).expect("the PNG exists"));
        let mut reader = decoder.read_info().expect("a PNG header");
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).expect("PNG pixels");
        assert!(
            info.width as f32 >= spec.size.0 && info.height as f32 >= spec.size.1,
            "{}: {}x{} is smaller than {:?}",
            spec.name,
            info.width,
            info.height,
            spec.size
        );
        let bpp = info.line_size / info.width as usize;
        let distinct: HashSet<&[u8]> = pixels[..info.line_size * info.height as usize]
            .chunks_exact(bpp)
            .collect();
        assert!(
            distinct.len() >= 64,
            "{}: only {} distinct colors",
            spec.name,
            distinct.len()
        );
        std::fs::remove_file(&out).ok();
    }
}
