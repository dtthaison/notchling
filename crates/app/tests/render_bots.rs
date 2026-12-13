#![cfg(target_os = "macos")]

use std::collections::HashSet;
use std::fs::File;
use std::process::Command;

use notchling_app::views::ViewSpec;

#[test]
#[ignore = "opens a window per view and captures it; needs a window server"]
fn renders_the_bots_views() {
    let views: Vec<&ViewSpec> = notchling_app::bots::renders::VIEWS
        .iter()
        .chain(notchling_app::bots::renders_assistant::VIEWS.iter())
        .chain(notchling_app::bots::renders_work::VIEWS.iter())
        .chain(notchling_app::bots::renders_build::VIEWS[..2].iter())
        .collect();
    for spec in views {
        let out = std::env::temp_dir().join(format!(
            "notchling-{}-{}.png",
            spec.name,
            std::process::id()
        ));
        let output = Command::new(env!("CARGO_BIN_EXE_notchling-app"))
            .args(["--render", spec.name, "--out"])
            .arg(&out)
            .output()
            .expect("run notchling-app");
        assert!(
            output.status.success(),
            "{}: exit {:?}\nstderr: {}",
            spec.name,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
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
