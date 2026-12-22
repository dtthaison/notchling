use super::{is_ok, json, world};
use notchling_engine::transcript::chat;

#[test]
fn chat_image_serves_a_picture_from_the_earlier_transcript_of_a_continued_session() {
    let continued = include_str!("../tests/fixtures/continued-pictures/transcript.jsonl");
    let world = world(&continued.lines().map(str::to_owned).collect::<Vec<_>>());
    let earlier = world.dir.write(
        "earlier.jsonl",
        include_str!("../tests/fixtures/continued-pictures/earlier.jsonl"),
    );
    let shown = chat::read_in(
        &earlier.to_string_lossy(),
        true,
        chat::DEFAULT_LIMIT,
        &world.dir.path("home"),
    );
    let image_id = &shown.messages[0].images[0].id;

    let reply = world.ask(json!({
        "id": 7, "op": "chat.image", "sessionId": "s1", "imageId": image_id
    }));

    assert!(is_ok(&reply), "{reply}");
    let frame = world.io.binaries().pop().expect("frame");
    assert_eq!(&frame[..4], b"IMG1");
    assert_eq!(&frame[4..8], &7u32.to_be_bytes());
    let picture = image::load_from_memory(&frame[8..]).expect("decodes");
    assert_eq!((picture.width(), picture.height()), (2, 1));
}
