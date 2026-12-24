use super::approvals::Approvals;
use super::cache;
use super::config::{self, Loaded, Server, Wire};
use super::gate;
use super::import::{self, Source};
use super::mask;
use super::names::valid_server;
use super::vault_refs;
use crate::cli::{BAD_REQUEST, FAILED, OK};
use crate::display::plain;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Context<'a> {
    pub home: &'a Path,
    pub user_home: Option<PathBuf>,
    pub folder: PathBuf,
}

pub const USAGE: &str = "usage:\n  notchling agent mcp list [<folder>] [--json] [--home <folder>]\n  notchling agent mcp add <name> [--replace] [--allow-http] [--env <KEY>=${vault:<entry>}]... -- <command> [args]\n  notchling agent mcp add <name> --url <url> [--replace] [--allow-http] [--header <Name>=${vault:<entry>}]... [--headers-helper <command>]\n  notchling agent mcp remove <name> [--home <folder>]\n  notchling agent mcp import --from claude|codex|antigravity [<folder>] [--json] [--replace] [--home <folder>]";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct Opts {
    json: bool,
    replace: bool,
    allow_http: bool,
    url: Option<String>,
    helper: Option<String>,
    from: Option<String>,
    env: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    words: Vec<String>,
    command: Vec<String>,
}

fn parse(rest: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        json: false,
        replace: false,
        allow_http: false,
        url: None,
        helper: None,
        from: None,
        env: Vec::new(),
        headers: Vec::new(),
        words: Vec::new(),
        command: Vec::new(),
    };
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs {what}."))
        };
        let pair = |text: String| {
            text.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .ok_or_else(|| format!("{arg} needs NAME=VALUE."))
        };
        match arg.as_str() {
            "--" => {
                o.command = it.cloned().collect();
                break;
            }
            "--json" => o.json = true,
            "--replace" => o.replace = true,
            "--allow-http" => o.allow_http = true,
            "--url" => o.url = Some(value("a URL")?),
            "--headers-helper" => o.helper = Some(value("a command")?),
            "--from" => o.from = Some(value("claude, codex or antigravity")?),
            "--env" => o.env.push(pair(value("KEY=${vault:<entry>}")?)?),
            "--header" => o.headers.push(pair(value("Name=${vault:<entry>}")?)?),
            flag if flag.starts_with("--") => {
                let shown = match flag.split_once('=') {
                    Some((name, _)) => format!("{}={}", mask::text(name), mask::HIDDEN),
                    None => mask::text(flag),
                };
                return Err(format!("Unknown option {shown}."));
            }
            word => o.words.push(word.to_string()),
        }
    }
    Ok(o)
}

fn secret_only(label: &str, pairs: &[(String, String)]) -> Result<(), String> {
    if pairs.iter().all(|(_, value)| vault_refs::has_refs(value)) {
        return Ok(());
    }
    Err(format!(
        "Each {label} value must use a Vault reference like ${{vault:<entry>}}; secrets never go in the config. Edit config.json by hand for a plain value."
    ))
}

pub fn run(rest: &[String], cx: &Context, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let Some((verb, rest)) = rest.split_first() else {
        let _ = writeln!(err, "{USAGE}");
        return BAD_REQUEST;
    };
    let opts = match parse(rest) {
        Ok(o) => o,
        Err(m) => {
            let _ = writeln!(err, "{m}\n{USAGE}");
            return BAD_REQUEST;
        }
    };
    let result = match verb.as_str() {
        "list" => list(&opts, cx, out),
        "add" => add(&opts, cx, out),
        "remove" => remove(&opts, cx, out),
        "import" => import_from(&opts, cx, out),
        _ => Err((
            BAD_REQUEST,
            format!("Unknown mcp command {}.\n{USAGE}", mask::text(verb)),
        )),
    };
    match result {
        Ok(()) => OK,
        Err((code, message)) => {
            let _ = writeln!(err, "{}", plain(&message));
            code
        }
    }
}

type Failure = (i32, String);

fn bad(message: impl Into<String>) -> Failure {
    (BAD_REQUEST, message.into())
}

fn failed(message: impl Into<String>) -> Failure {
    (FAILED, message.into())
}

fn show(out: &mut dyn Write, value: &Value) {
    let _ = writeln!(
        out,
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
}

fn folder_arg(opts: &Opts, cx: &Context) -> PathBuf {
    opts.words
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| cx.folder.clone())
}

fn list(opts: &Opts, cx: &Context, out: &mut dyn Write) -> Result<(), Failure> {
    let folder = folder_arg(opts, cx);
    let Loaded {
        servers,
        mut warnings,
    } = config::load(cx.home, Some(&folder), None);
    warnings.extend(servers.iter().filter_map(Server::credential_warning));
    let approvals = Approvals::at(cx.home);
    if opts.json {
        let rows: Vec<Value> = servers
            .iter()
            .map(|s| {
                let mut row = json!({
                    "name": s.shown_name(),
                    "kind": s.kind(),
                    "origin": s.origin.name(),
                    "summary": s.summary(),
                    "approved": approvals.contains(&s.hash()),
                    "secrets": s.shown_entries(),
                    "tools": cache::read(cx.home, &s.hash()).map(|t| t.len()),
                });
                if let Some(helper) = s.helper() {
                    row["headersHelper"] = json!(gate::shown_helper(helper));
                }
                row
            })
            .collect();
        show(out, &json!({"servers": rows, "warnings": warnings}));
        return Ok(());
    }
    if servers.is_empty() {
        let _ = writeln!(
            out,
            "No MCP servers. Add one with: notchling agent mcp add <name> -- <command>"
        );
    }
    for s in &servers {
        let state = if approvals.contains(&s.hash()) {
            "approved"
        } else {
            "needs approval"
        };
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}",
            plain(&s.shown_name()),
            s.kind(),
            s.origin.name(),
            state,
            plain(&s.summary())
        );
        if let Some(helper) = s.helper() {
            let _ = writeln!(
                out,
                "  headers from: {}",
                plain(&gate::shown_helper(helper))
            );
        }
    }
    for w in &warnings {
        let _ = writeln!(out, "Note: {}", plain(w));
    }
    Ok(())
}

fn add(opts: &Opts, cx: &Context, out: &mut dyn Write) -> Result<(), Failure> {
    let name = opts
        .words
        .first()
        .ok_or_else(|| bad("mcp add needs a name."))?;
    if !gate::passes(gate::Slot::Name, name) {
        return Err(bad(gate::SECRET));
    }
    if !valid_server(name) {
        return Err(bad(format!("That {}.", config::BAD_NAME)));
    }
    secret_only("--env", &opts.env).map_err(bad)?;
    secret_only("--header", &opts.headers).map_err(bad)?;
    let mut server = match (&opts.url, opts.command.split_first()) {
        (Some(_), Some(_)) => return Err(bad("Give a command or --url, not both.")),
        (Some(url), None) => {
            if !opts.env.is_empty() {
                return Err(bad("--env is for command servers; use --header."));
            }
            let mut s = Server::http(name, url);
            if let Wire::Http {
                headers, helper, ..
            } = &mut s.wire
            {
                headers.extend(opts.headers.iter().cloned());
                helper.clone_from(&opts.helper);
            }
            s
        }
        (None, Some((command, args))) => {
            if !opts.headers.is_empty() {
                return Err(bad("--header is for --url servers; use --env."));
            }
            if opts.helper.is_some() {
                return Err(bad("--headers-helper is for --url servers."));
            }
            let mut s = Server::stdio(name, command, args);
            if let Wire::Stdio { env, .. } = &mut s.wire {
                env.extend(opts.env.iter().cloned());
            }
            s
        }
        (None, None) => return Err(bad("mcp add needs -- <command> [args] or --url <url>.")),
    };
    server.allow_http = opts.allow_http;
    let server = gate::checked(name, &server.to_json()).map_err(|r| bad(r.message()))?;
    config::save(cx.home, &server, opts.replace).map_err(bad)?;
    Approvals::at(cx.home)
        .add(&server.hash(), name, now())
        .map_err(failed)?;
    let warnings: Vec<String> = server.credential_warning().into_iter().collect();
    if opts.json {
        show(
            out,
            &json!({"added": name, "server": server.masked_json(), "warnings": warnings}),
        );
    } else {
        let _ = writeln!(out, "Added MCP server {}.", plain(name));
        for w in &warnings {
            let _ = writeln!(out, "Note: {}", plain(w));
        }
    }
    Ok(())
}

fn remove(opts: &Opts, cx: &Context, out: &mut dyn Write) -> Result<(), Failure> {
    let name = opts
        .words
        .first()
        .ok_or_else(|| bad("mcp remove needs a name."))?;
    let loaded = config::load(cx.home, None, None);
    let server = loaded.servers.into_iter().find(|s| &s.name == name);
    let removed = config::remove(cx.home, name).map_err(failed)?;
    if !removed {
        return Err(bad(format!(
            "No MCP server {} in the agent home.",
            mask::text(name)
        )));
    }
    if let Some(server) = server {
        let hash = server.hash();
        let _ = Approvals::at(cx.home).remove(&hash);
        cache::remove(cx.home, &hash);
    }
    if opts.json {
        show(out, &json!({"removed": mask::text(name)}));
    } else {
        let _ = writeln!(out, "Removed MCP server {}.", plain(&mask::text(name)));
    }
    Ok(())
}

fn import_from(opts: &Opts, cx: &Context, out: &mut dyn Write) -> Result<(), Failure> {
    let source = opts
        .from
        .as_deref()
        .and_then(Source::parse)
        .ok_or_else(|| bad("mcp import needs --from claude, codex or antigravity."))?;
    let user_home = cx
        .user_home
        .clone()
        .ok_or_else(|| bad("The home folder isn't known; set HOME."))?;
    let folder = folder_arg(opts, cx);
    let found = import::read(source, &user_home, Some(&folder));
    let mut rows: Vec<Value> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut warnings = found.warnings.clone();
    warnings.extend(
        found
            .found
            .iter()
            .filter_map(|item| item.server.credential_warning()),
    );
    for item in &found.found {
        let refused = !gate::server_passes(&item.server);
        let status = if refused {
            "skipped"
        } else {
            match config::save(cx.home, &item.server, opts.replace) {
                Ok(()) => "added",
                Err(m) if m.contains(config::EXISTS) => "exists",
                Err(m) => return Err(failed(m)),
            }
        };
        let mut row = item.to_json();
        row["status"] = json!(status);
        if refused {
            row["secrets"] = json!([]);
        }
        rows.push(row);
        lines.push(format!(
            "{}\t{}\t{}",
            plain(&mask::text(&item.server.name)),
            status,
            plain(&item.server.summary())
        ));
        if refused {
            continue;
        }
        for need in &item.needs {
            lines.push(format!(
                "  needs a Vault secret for {}: {}",
                plain(&need.key),
                plain(&need.request)
            ));
        }
    }
    if opts.json {
        show(
            out,
            &json!({"source": source.name(), "servers": rows, "warnings": warnings}),
        );
        return Ok(());
    }
    if lines.is_empty() {
        let _ = writeln!(out, "No MCP servers found in {}.", source.name());
    }
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    for w in &warnings {
        let _ = writeln!(out, "Note: {}", plain(w));
    }
    Ok(())
}
