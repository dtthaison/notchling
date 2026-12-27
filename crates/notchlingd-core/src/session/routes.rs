use notchling_engine::contract::commands::{
    split, unknown_among, AppAction, Ground, NotLoaded, SlashRoute,
};
use notchling_engine::contract::{Tool, ToolCommands};
use notchling_engine::control::slash::word_of;
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};

fn refused(message: impl Into<String>, reason: &str) -> ApiError {
    ApiError::bad_request(message).with_reason(reason)
}

fn routed(mut error: ApiError, route: SlashRoute) -> ApiError {
    let mut row = json!({});
    route.write_to(&mut row);
    if let Value::Object(fields) = row {
        for (key, value) in fields {
            error = error.with_field(&key, value);
        }
    }
    error
}

pub(crate) fn not_loaded(why: NotLoaded, tool: Tool) -> ApiError {
    match why {
        NotLoaded::NotOpen => refused(t::chat::slash_not_loaded(), "not_loaded"),
        NotLoaded::InApp => refused(t::chat::slash_in_app(tool.title()), "not_here"),
    }
}

pub(crate) fn not_here() -> ApiError {
    refused(t::chat::slash_not_here(), "not_here")
}

pub(crate) fn unknown(word: &str, tool: Tool) -> ApiError {
    refused(
        t::chat::slash_unknown(word, tool.title()),
        "unknown_command",
    )
}

pub(crate) fn unavailable() -> ApiError {
    refused(t::chat::slash_compact_unavailable(), "not_available")
}

pub(crate) fn needs_value(name: &str, route: SlashRoute) -> ApiError {
    let error = refused(
        t::chat::slash_needs_value(&format!("/{name}")),
        "needs_value",
    );
    routed(error, route)
}

pub(crate) fn use_command(name: &str, route: SlashRoute) -> ApiError {
    let error = refused(
        t::chat::slash_use_command(&format!("/{name}")),
        "use_command",
    );
    routed(error, route)
}

pub(crate) fn for_the_app(tool: Tool, name: &str, route: SlashRoute) -> Option<ApiError> {
    if !matches!(route, SlashRoute::Terminal | SlashRoute::App(_)) {
        return None;
    }
    let (words, reason) = route.refusal(name, tool.title())?;
    Some(routed(refused(words, reason), route))
}

pub(crate) fn refuse_listed(tool: Tool, text: &str, ground: &Ground<'_>) -> Result<(), ApiError> {
    if word_of(text).is_none() {
        return Ok(());
    }
    let (name, rest) = split(text);
    let route = tool.slash_route(name, rest);
    if route == SlashRoute::Message || route == SlashRoute::App(AppAction::Chrome) {
        return Ok(());
    }
    let Ok(listed) = tool.commands(ground) else {
        return Ok(());
    };
    if unknown_among(text, &listed).is_some() {
        return Ok(());
    }
    Err(for_the_app(tool, name, route).unwrap_or_else(|| use_command(name, route)))
}
