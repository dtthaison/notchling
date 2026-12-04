use super::{Message, Role};
use crate::pictures::Picture;
use serde_json::{json, Value};

fn parts(text: &str, pictures: &[Picture]) -> Vec<Value> {
    let mut content = vec![json!({"type": "text", "text": text})];
    content.extend(
        pictures
            .iter()
            .map(|picture| json!({"type": "image_url", "image_url": {"url": picture.data_url()}})),
    );
    content
}

pub(super) fn user_content(message: &Message) -> Value {
    if message.images.is_empty() {
        json!(message.content)
    } else {
        json!(parts(&message.content, &message.images))
    }
}

pub(super) fn messages_json(
    messages: &[Message],
    message_json: impl Fn(&Message) -> Value,
) -> Vec<Value> {
    let mut output = Vec::with_capacity(messages.len());
    let mut tool_images = Vec::new();
    for message in messages {
        if message.role != Role::Tool && !tool_images.is_empty() {
            output.push(json!({"role": "user", "content": std::mem::take(&mut tool_images)}));
        }
        output.push(message_json(message));
        if message.role == Role::Tool && !message.images.is_empty() {
            tool_images.extend(parts(
                &format!(
                    "Image from tool call {}: {}",
                    message.tool_call_id.as_deref().unwrap_or_default(),
                    message.content
                ),
                &message.images,
            ));
        }
    }
    if !tool_images.is_empty() {
        output.push(json!({"role": "user", "content": tool_images}));
    }
    output
}
