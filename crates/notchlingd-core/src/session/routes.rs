use notchling_engine::contract::commands::{AppAction, SlashRoute};
use notchling_engine::contract::Tool;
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

pub(crate) fn not_loaded() -> ApiError {
    refused(t::chat::slash_not_loaded(), "not_loaded")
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
    let command = format!("/{name}");
    let error = match route {
        SlashRoute::Terminal => refused(
            t::chat::slash_terminal(&command, tool.title()),
            "needs_terminal",
        ),
        SlashRoute::App(AppAction::ModelPicker) => {
            refused(t::chat::slash_model_picker(&command), "app_action")
        }
        SlashRoute::App(AppAction::NewSession) => {
            refused(t::chat::slash_new_session(&command), "app_action")
        }
        SlashRoute::App(AppAction::DeleteSession) => {
            refused(t::chat::slash_delete(&command), "app_action")
        }
        SlashRoute::App(AppAction::Nothing) => {
            refused(t::chat::slash_nothing(&command), "app_action")
        }
        SlashRoute::App(AppAction::Chrome)
        | SlashRoute::Message
        | SlashRoute::Option(_)
        | SlashRoute::Compact => return None,
    };
    Some(routed(error, route))
}
