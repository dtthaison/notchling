use crate::contract::commands::{
    AppAction, Command, Commands, Ground, NotLoaded, SendBy, SlashRoute, Source,
};
use crate::tools::codex::commands::{self as codex, Route};

pub struct CodexSlash;

impl Commands for CodexSlash {
    fn state_op(&self) -> Option<&'static str> {
        None
    }

    fn send_by(&self) -> SendBy {
        SendBy::Never
    }

    fn list(&self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded> {
        let default = ground.home.join(".codex");
        let built_in = codex::all();
        Ok(codex::available(ground.codex_home.unwrap_or(&default))
            .into_iter()
            .map(|c| {
                let source = if built_in.iter().any(|b| b.name == c.name) {
                    Source::BuiltIn
                } else {
                    Source::Custom
                };
                Command::of(c, source)
            })
            .collect())
    }

    fn route(&self, name: &str, _args: &str) -> SlashRoute {
        match codex::route(&name.to_lowercase()) {
            Route::ModelPicker => SlashRoute::App(AppAction::ModelPicker),
            Route::NewSession => SlashRoute::App(AppAction::NewSession),
            Route::Delete => SlashRoute::App(AppAction::DeleteSession),
            Route::Ignore => SlashRoute::App(AppAction::Nothing),
            Route::Terminal => SlashRoute::Terminal,
        }
    }
}
