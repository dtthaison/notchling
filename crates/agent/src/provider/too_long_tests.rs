use super::*;

#[test]
fn the_limit_is_read_from_what_each_server_says() {
    for (code, body, limit) in [
        (
            400,
            "This model's maximum context length is 8192 tokens. However, you requested 9000 tokens (8500 in the messages, 400 in the functions, and 100 in the completion).",
            Some(8192),
        ),
        (
            400,
            r#"{"error":{"code":400,"message":"the request exceeds the available context size, try increasing it","type":"exceed_context_size_error","n_prompt_tokens":9000,"n_ctx":4096}}"#,
            Some(4096),
        ),
        (
            500,
            "request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it",
            Some(8192),
        ),
        (
            400,
            "prompt is too long: 210000 tokens > 200000 maximum",
            Some(200_000),
        ),
        (
            400,
            "The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).",
            Some(1_048_576),
        ),
        (
            400,
            "Prompt contains 40000 tokens and 0 draft tokens, too large for model with 32768 maximum context length",
            Some(32768),
        ),
        (
            400,
            "Trying to keep the first 9000 tokens when context the overflows. However, the model is loaded with context length of only 4,096 tokens",
            Some(4096),
        ),
        (
            400,
            "Range of input length should be [1, 129024]",
            Some(129_024),
        ),
        (
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"input length and `max_tokens` exceed context limit: 188240 + 21333 > 200000, decrease input length or `max_tokens` and try again"}}"#,
            Some(200_000),
        ),
        (
            422,
            r#"{"error":"Input validation error: `inputs` tokens + `max_new_tokens` must be <= 4096. Given: 5000 `inputs` tokens and 100 `max_new_tokens`","error_type":"validation"}"#,
            Some(4096),
        ),
        (
            422,
            r#"{"error":"Input validation error: `inputs` must have less than 1024 tokens. Given: 5000","error_type":"validation"}"#,
            Some(1024),
        ),
        (
            413,
            r#"{"error":{"code":"context_length_exceeded","message":"Please reduce the length."}}"#,
            None,
        ),
    ] {
        assert_eq!(too_long(code, body), Some(limit), "{body}");
    }
}

#[test]
fn another_refusal_is_not_about_the_length() {
    for (code, body) in [
        (429, "This model's maximum context length is 8192 tokens."),
        (429, "Too many tokens per minute, slow down."),
        (400, "Tool calls are not supported."),
        (500, "Failed to parse tool call arguments as JSON"),
        (413, "<html>413 Request Entity Too Large</html>"),
        (
            422,
            r#"{"detail":[{"loc":["body","tools"],"msg":"Field required","input":{"messages":"the maximum context length is 8192 tokens"}}]}"#,
        ),
        (
            422,
            r#"{"error":"Input validation error: `max_new_tokens` must be <= 512. Given: 1024"}"#,
        ),
        (
            400,
            r#"{"message":"[{'type': 'string_type', 'loc': ('body', 'messages'), 'input': 'the maximum context length is 8192 tokens'}]","code":400}"#,
        ),
        (
            400,
            r#"[{"type":"string_type","input":"the maximum context length is 8192 tokens"#,
        ),
        (400, ""),
    ] {
        assert_eq!(too_long(code, body), None, "{body}");
    }
}
