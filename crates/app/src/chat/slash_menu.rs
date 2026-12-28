use std::collections::HashMap;

use notchling_engine::contract::commands::{split, unknown_among, Command, SendBy, Source};
use notchling_engine::control::slash::{matches, SlashCommand};
use serde_json::Value;

pub const ROWS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Message,
    Terminal,
    Option(String),
    App(String),
    Compact,
}

impl Route {
    fn from_kind(kind: &str, row: &Value) -> Route {
        let field = |key: &str| {
            row.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        match kind {
            "terminal" => Route::Terminal,
            "option" => Route::Option(field("option")),
            "app" => Route::App(field("action")),
            "compact" => Route::Compact,
            _ => Route::Message,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedCommand {
    pub command: SlashCommand,
    pub route: Route,
    pub route_with_value: Option<Route>,
    pub source: String,
    pub available: bool,
}

impl ListedCommand {
    fn to_contract(&self) -> Command {
        Command {
            name: self.command.name.clone(),
            description: self.command.description.clone(),
            argument_hint: self.command.argument_hint.clone(),
            source: match self.source.as_str() {
                "built_in" => Source::BuiltIn,
                "custom" => Source::Custom,
                "plugin" => Source::Plugin,
                _ => Source::Session,
            },
            available: self.available,
        }
    }
}

pub fn parse_reply(reply: &Value) -> Option<Vec<ListedCommand>> {
    let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
    let array = reply.get("commands")?.as_array()?;
    Some(
        array
            .iter()
            .filter_map(|row| {
                let name = text(row, "name")?;
                let kind = row
                    .get("route")
                    .and_then(Value::as_str)
                    .unwrap_or("message");
                let route_with_value = row
                    .get("routeWithValue")
                    .and_then(Value::as_str)
                    .map(|value| Route::from_kind(value, row));
                Some(ListedCommand {
                    command: SlashCommand {
                        name,
                        description: text(row, "description").unwrap_or_default(),
                        argument_hint: text(row, "argumentHint"),
                    },
                    route: Route::from_kind(kind, row),
                    route_with_value,
                    source: text(row, "source").unwrap_or_default(),
                    available: row
                        .get("available")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                })
            })
            .collect(),
    )
}

pub fn slash_list(commands: &[ListedCommand]) -> Vec<SlashCommand> {
    commands.iter().map(|c| c.command.clone()).collect()
}

pub fn find_command<'a>(commands: &'a [ListedCommand], name: &str) -> Option<&'a ListedCommand> {
    commands
        .iter()
        .find(|c| c.command.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            commands.iter().find(|c| {
                c.command
                    .name
                    .rsplit(':')
                    .next()
                    .is_some_and(|short| short.eq_ignore_ascii_case(name))
            })
        })
}

pub fn effective_route(command: &ListedCommand, args: &str) -> Route {
    if !args.is_empty() {
        if let Some(route) = &command.route_with_value {
            return route.clone();
        }
    }
    command.route.clone()
}

pub fn unknown_in_listed(commands: &[ListedCommand], text: &str) -> Option<String> {
    let contract: Vec<Command> = commands.iter().map(ListedCommand::to_contract).collect();
    unknown_among(text, &contract)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandState {
    Empty,
    NotLoaded,
    Loaded(Vec<ListedCommand>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshKey {
    pub agy_change: u64,
    pub row_change: u64,
    pub connection: u64,
    pub cwd: String,
}

#[derive(Clone, Debug)]
struct CacheEntry {
    state: CommandState,
    key: Option<RefreshKey>,
    in_flight: Option<(u64, RefreshKey)>,
}

#[derive(Clone, Debug, Default)]
pub struct CommandCache {
    next_seq: u64,
    entries: HashMap<String, CacheEntry>,
}

impl CommandCache {
    pub fn state_for(&self, id: &str) -> &CommandState {
        self.entries
            .get(id)
            .map_or(&CommandState::Empty, |entry| &entry.state)
    }

    pub fn has_entry(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn first_loading(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|entry| entry.state == CommandState::Empty && entry.in_flight.is_some())
    }

    pub fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }

    pub fn needs_fetch(&self, id: &str, key: &RefreshKey) -> bool {
        match self.entries.get(id) {
            None => true,
            Some(entry) => entry.in_flight.is_none() && entry.key.as_ref() != Some(key),
        }
    }

    pub fn start(&mut self, id: &str, key: RefreshKey) -> Option<u64> {
        self.start_refresh(id, key, false)
    }

    pub fn start_refresh(&mut self, id: &str, key: RefreshKey, force: bool) -> Option<u64> {
        if let Some(entry) = self.entries.get(id) {
            if entry.in_flight.is_some() || (!force && entry.key.as_ref() == Some(&key)) {
                return None;
            }
        }
        self.next_seq = self.next_seq.wrapping_add(1);
        let seq = self.next_seq;
        let entry = self.entries.entry(id.to_owned()).or_insert(CacheEntry {
            state: CommandState::Empty,
            key: None,
            in_flight: None,
        });
        entry.in_flight = Some((seq, key));
        Some(seq)
    }

    pub fn finish(&mut self, id: &str, seq: u64, key: RefreshKey, state: CommandState) -> bool {
        let Some(entry) = self.entries.get_mut(id) else {
            return false;
        };
        if entry.in_flight.as_ref().map(|(s, _)| *s) != Some(seq) {
            return false;
        }
        entry.in_flight = None;
        entry.key = Some(key);
        entry.state = state;
        true
    }

    pub fn finish_failed(&mut self, id: &str, seq: u64) -> bool {
        let Some(entry) = self.entries.get_mut(id) else {
            return false;
        };
        if entry.in_flight.as_ref().map(|(s, _)| *s) != Some(seq) {
            return false;
        }
        entry.in_flight = None;
        entry.key = None;
        true
    }

    pub fn drop_stale(&mut self, id: &str, seq: u64) {
        if let Some(entry) = self.entries.get_mut(id) {
            if entry.in_flight.as_ref().map(|(s, _)| *s) == Some(seq) {
                entry.in_flight = None;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickAction {
    Insert,
    Hold(String),
}

pub fn note_for_route(command: &ListedCommand, args: &str, tool_title: &str) -> Option<String> {
    use notchling_locale::chat as words;
    let shown = format!("/{}", command.command.name);
    match effective_route(command, args) {
        Route::Message => None,
        Route::Compact if command.available => None,
        Route::Compact => Some(words::slash_compact_unavailable().to_owned()),
        Route::Terminal => Some(words::slash_terminal(&shown, tool_title)),
        Route::Option(option) => Some(picker_note(&shown, &option)),
        Route::App(action) => match action.as_str() {
            "chrome" => None,
            "model_picker" => Some(words::slash_model_picker(&shown)),
            "new_session" => Some(words::slash_new_session(&shown)),
            "delete_session" => Some(words::slash_delete(&shown)),
            "nothing" => Some(words::slash_nothing(&shown)),
            _ => None,
        },
    }
}

pub fn pick_action(command: &ListedCommand, send_by: SendBy, tool_title: &str) -> PickAction {
    if send_by == SendBy::Terminal {
        return PickAction::Insert;
    }
    match note_for_route(command, "", tool_title) {
        Some(note) => PickAction::Hold(note),
        None => PickAction::Insert,
    }
}

pub fn listed_route_for(commands: &[ListedCommand], text: &str) -> Option<(ListedCommand, Route)> {
    notchling_engine::control::slash::word_of(text)?;
    let (name, rest) = split(text);
    let command = find_command(commands, name)?;
    let route = effective_route(command, rest);
    Some((command.clone(), route))
}

pub fn query(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.contains(char::is_whitespace)).then_some(rest)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingEnter {
    pub id: String,
    pub text: String,
    pub generation: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlashMenu {
    pub selected: usize,
    pub hidden_at: Option<String>,
    pub pending_enter: Option<PendingEnter>,
    next_enter: u64,
}

impl SlashMenu {
    pub fn rows(&self, text: &str, commands: &[SlashCommand]) -> Vec<SlashCommand> {
        if self.hidden_at.as_deref() == Some(text) {
            return Vec::new();
        }
        match query(text) {
            Some(typed) => matches(typed, commands, ROWS),
            None => Vec::new(),
        }
    }

    pub fn step(&mut self, by: i32, count: usize) {
        if count == 0 {
            self.selected = 0;
            return;
        }
        let count = count as i32;
        let at = (self.selected.min(count as usize - 1) as i32 + by).rem_euclid(count);
        self.selected = at as usize;
    }

    pub fn typed(&mut self, text: &str) {
        self.selected = 0;
        if self.pending_enter.as_ref().is_some_and(|p| p.text != text) {
            self.pending_enter = None;
        }
        if self.hidden_at.as_deref() != Some(text) {
            self.hidden_at = None;
        }
    }

    pub fn wait_enter(&mut self, id: String, text: String) -> Option<u64> {
        if self
            .pending_enter
            .as_ref()
            .is_some_and(|p| p.id == id && p.text == text)
        {
            return None;
        }
        self.next_enter = self.next_enter.wrapping_add(1);
        let generation = self.next_enter;
        self.pending_enter = Some(PendingEnter {
            id,
            text,
            generation,
        });
        Some(generation)
    }

    pub fn take_pending_enter(&mut self, id: &str) -> Option<PendingEnter> {
        self.pending_enter.take_if(|p| p.id == id)
    }

    pub fn take_pending_enter_gen(&mut self, generation: u64) -> Option<PendingEnter> {
        self.pending_enter.take_if(|p| p.generation == generation)
    }

    pub fn clear_pending_enter(&mut self) {
        self.pending_enter = None;
    }
}

pub fn checks_here(remote: bool, config_dir: Option<&str>) -> bool {
    !remote && config_dir.is_none()
}

fn route_from_contract(route: notchling_engine::contract::commands::SlashRoute) -> Route {
    use notchling_engine::contract::commands::SlashRoute;
    match route {
        SlashRoute::Message => Route::Message,
        SlashRoute::Terminal => Route::Terminal,
        SlashRoute::Option(opt) => Route::Option(opt.to_owned()),
        SlashRoute::App(action) => Route::App(action.word().to_owned()),
        SlashRoute::Compact => Route::Compact,
    }
}

pub fn local_commands(
    tool: notchling_engine::contract::Tool,
    home: &std::path::Path,
    claude_dir: Option<&std::path::Path>,
    codex_dir: &std::path::Path,
    cwd: &str,
) -> Option<Vec<ListedCommand>> {
    use notchling_engine::contract::commands::Ground;
    use notchling_engine::contract::ToolCommands;
    if !tool.reads_commands_locally() {
        return None;
    }
    let ground = Ground {
        claude_dir,
        codex_home: Some(codex_dir),
        ..Ground::at(home, cwd)
    };
    let listed = tool.commands(&ground).ok()?;
    Some(
        listed
            .into_iter()
            .map(|c| {
                let route = route_from_contract(tool.slash_route(&c.name, ""));
                let route_with_value = tool
                    .slash_route_with_value(&c.name)
                    .map(route_from_contract);
                ListedCommand {
                    command: c.slash(),
                    route,
                    route_with_value,
                    source: c.source.word().to_owned(),
                    available: c.available,
                }
            })
            .collect(),
    )
}

pub fn unknown_for(
    tool: notchling_engine::contract::Tool,
    home: &std::path::Path,
    cwd: &str,
    text: &str,
) -> Option<String> {
    unknown_for_at(tool, home, None, cwd, text)
}

pub fn unknown_for_at(
    tool: notchling_engine::contract::Tool,
    home: &std::path::Path,
    claude_dir: Option<&std::path::Path>,
    cwd: &str,
    text: &str,
) -> Option<String> {
    use notchling_engine::contract::commands::Ground;
    use notchling_engine::contract::ToolCommands;
    let ground = Ground {
        claude_dir,
        ..Ground::at(home, cwd)
    };
    let commands: Vec<SlashCommand> = tool
        .commands(&ground)
        .ok()?
        .iter()
        .map(Command::slash)
        .collect();
    notchling_engine::control::slash::unknown_word(text, &commands)
}

fn picker_note(command: &str, option: &str) -> String {
    use notchling_locale::chat as words;
    match option {
        "model" => words::slash_pick_model(command),
        "effort" => words::slash_pick_effort(command),
        _ => words::slash_pick_mode(command),
    }
}

pub fn compacts(tool: notchling_engine::contract::Tool, text: &str) -> bool {
    use notchling_engine::contract::commands::{split, SlashRoute};
    use notchling_engine::contract::ToolCommands;
    if notchling_engine::control::slash::word_of(text).is_none() {
        return false;
    }
    let (name, rest) = split(text);
    tool.slash_route(name, rest) == SlashRoute::Compact
}

pub fn not_a_message(
    tool: notchling_engine::contract::Tool,
    home: &std::path::Path,
    codex_home: &std::path::Path,
    cwd: &str,
    text: &str,
) -> Option<String> {
    use notchling_engine::contract::commands::{split, unknown_among, Ground, SendBy, SlashRoute};
    use notchling_engine::contract::ToolCommands;
    if tool.command_send_by() == SendBy::Terminal {
        return None;
    }
    notchling_engine::control::slash::word_of(text)?;
    let (name, rest) = split(text);
    let words = match tool.slash_route(name, rest) {
        SlashRoute::Compact => return None,
        SlashRoute::Option(option) => picker_note(&format!("/{name}"), option),
        route => route.refusal(name, tool.title())?.0,
    };
    let ground = Ground {
        codex_home: Some(codex_home),
        ..Ground::at(home, cwd)
    };
    let listed = tool.commands(&ground).ok()?;
    unknown_among(text, &listed).is_none().then_some(words)
}

pub fn picked(command: &SlashCommand) -> String {
    format!("/{} ", command.name)
}

#[cfg(test)]
#[path = "slash_unknown_tests.rs"]
mod unknown_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: String::new(),
            argument_hint: None,
        }
    }

    #[test]
    fn the_list_shows_only_while_a_command_is_typed() {
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("/com"), Some("com"));
        assert_eq!(query("/compact now"), None);
        assert_eq!(query("fix /com"), None);
        assert_eq!(query(""), None);
    }

    #[test]
    fn rows_narrow_as_you_type_and_esc_hides_them_until_the_text_changes() {
        let all = vec![command("clear"), command("compact"), command("context")];
        let mut menu = SlashMenu::default();
        assert_eq!(menu.rows("/", &all).len(), 3);
        let names: Vec<String> = menu.rows("/co", &all).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["compact", "context"]);
        menu.hidden_at = Some("/co".into());
        assert!(menu.rows("/co", &all).is_empty());
        menu.typed("/com");
        assert_eq!(menu.rows("/com", &all).len(), 1);
    }

    #[test]
    fn up_and_down_wrap_round() {
        let mut menu = SlashMenu::default();
        menu.step(-1, 3);
        assert_eq!(menu.selected, 2);
        menu.step(1, 3);
        assert_eq!(menu.selected, 0);
        menu.selected = 7;
        menu.step(1, 3);
        assert_eq!(menu.selected, 0, "a list that shrank starts from its end");
    }

    #[test]
    fn a_picked_command_leaves_room_for_its_arguments() {
        assert_eq!(picked(&command("review")), "/review ");
    }

    #[test]
    fn one_request_in_flight_per_session_and_failed_read_is_not_cached() {
        let key = |agy_change: u64| RefreshKey {
            agy_change,
            row_change: 0,
            connection: 1,
            cwd: "/a".into(),
        };
        let mut cache = CommandCache::default();
        let seq = cache.start("s1", key(0)).unwrap();
        assert!(cache.start("s1", key(1)).is_none());
        assert!(cache.finish_failed("s1", seq));
        assert!(cache.start("s1", key(0)).is_some());
    }

    #[test]
    fn find_command_matches_short_name_and_prefers_exact_name() {
        let prompt = ListedCommand {
            command: command("prompts:foo"),
            route: Route::Terminal,
            route_with_value: None,
            source: "custom".into(),
            available: true,
        };
        let exact = ListedCommand {
            command: command("review"),
            route: Route::Terminal,
            route_with_value: None,
            source: "built_in".into(),
            available: true,
        };
        let prompt_review = ListedCommand {
            command: command("prompts:review"),
            route: Route::Terminal,
            route_with_value: None,
            source: "custom".into(),
            available: true,
        };
        let list = [prompt_review, exact, prompt];
        assert_eq!(
            find_command(&list, "foo").map(|c| c.command.name.as_str()),
            Some("prompts:foo")
        );
        assert_eq!(
            find_command(&list, "FOO").map(|c| c.command.name.as_str()),
            Some("prompts:foo")
        );
        assert_eq!(
            find_command(&list, "prompts:foo").map(|c| c.command.name.as_str()),
            Some("prompts:foo")
        );
        assert_eq!(
            find_command(&list, "review").map(|c| c.command.name.as_str()),
            Some("review")
        );
    }
}
