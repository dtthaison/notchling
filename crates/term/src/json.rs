use serde_json::Value;

pub fn parse_leading(data: &[u8]) -> Option<Value> {
    let mut stream = serde_json::Deserializer::from_slice(data).into_iter::<Value>();
    let first = stream.next()?.ok()?;
    let tail = data.get(stream.byte_offset()..)?;
    tail.iter()
        .all(|b| matches!(b, b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n'))
        .then_some(first)
}

pub fn parse_object(data: &[u8]) -> Option<Value> {
    parse_leading(data).filter(Value::is_object)
}
