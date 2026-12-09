mod argv;
mod parse;
mod presets;
mod run;
mod secret;
mod spec;

pub use argv::{add_argv, login_argv, remove_argv, show_argv, LIST_ARGV};
pub use parse::{login_url, parse_get, parse_list, strip_terminal, Row, State};
pub use presets::{preset, Preset, PRESETS};
pub use run::{binary, login, run_claude, LoginEnd, LoginRun, Ran};
pub use secret::{looks_secret_key, looks_secret_text};
pub use spec::{check_url, valid_name, Kind, Pair, Scope, Spec, BAD_NAME, SECRET};

#[cfg(test)]
#[path = "tests_argv.rs"]
mod tests_argv;
#[cfg(test)]
#[path = "tests_parse.rs"]
mod tests_parse;
#[cfg(all(test, unix))]
#[path = "tests_run.rs"]
mod tests_run;
#[cfg(test)]
#[path = "tests_spec.rs"]
mod tests_spec;
