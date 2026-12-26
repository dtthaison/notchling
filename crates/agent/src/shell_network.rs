use crate::auto_hard_ask::{path_ask, path_starts_itself, secret_in_url};
use crate::auto_hard_ask::{AGENT_SETTINGS, SECRET_FILE, SECRET_READ, SECRET_URL};
use crate::auto_shell::{command_ask, name_of, remote, Check};
use crate::auto_shell::{NOT_PLAIN, REMOTE, SENDS, SHELLS};
use crate::forge::github;
use crate::shell_confined::{code_in, Place, NEEDS_NETWORK};
use crate::shell_loose;
use crate::shell_options::{tool, Tool};
use crate::shell_plain::{plain_steps, Plain};
use crate::shell_reads::{only_prints, JQ_ACTS};
use crate::shell_sed::sed_files;
use crate::shell_split::Command;
use crate::shell_wraps::{strip, without};
use crate::tools::paths::lexical;
use regex::Regex;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) type Settings = (&'static str, PathBuf);

type Ask<T> = Result<T, &'static str>;

pub(crate) const HEADER: &str = "sends a header that may hold a secret or change what is done";
pub(crate) const DEVICE: &str = "may change something on a device";
pub(crate) const OUTSIDE: &str = "writes outside the project and temporary folders";
pub(crate) const OWN_SETTINGS: &str = "may take options from a settings file of its own";
pub(crate) const STARTS: &str = "writes a file that runs or gives instructions by itself";

const CLIENTS: &[&str] = &["curl", "wget", "adb", "dig", "host", "nslookup", "ping"];
const READERS: &[&str] = &[
    "cat", "head", "tail", "grep", "egrep", "fgrep", "sort", "uniq", "wc", "cut", "jq", "ls",
    "file",
];
const MORE_READERS: &[Tool] = &[
    Tool::new("strings", "ao#", "nt", "", "all bytes= radix="),
    Tool::new(
        "gunzip",
        "cdfkq",
        "",
        "",
        "stdout to-stdout decompress force keep quiet",
    ),
    Tool::new("zcat", "fq", "", "", "force quiet"),
];
const DIRS_MOST: usize = 16;
const FETCHERS: &[&str] = &[
    github::CLI,
    "npm",
    "npx",
    "pnpm",
    "pnpx",
    "yarn",
    "bun",
    "bunx",
    "pip",
    "pip3",
    "pipx",
    "uv",
    "uvx",
    "poetry",
    "gem",
    "bundle",
    "pod",
    "brew",
    "docker",
    "podman",
    "apt",
    "apt-get",
    "conda",
    "mamba",
    "composer",
    "corepack",
    "rustup",
];
const FETCHES: &[(&str, &[&str])] = &[
    ("git", &["fetch", "pull", "clone", "ls-remote", "submodule"]),
    ("cargo", &["add", "fetch", "install", "search", "update"]),
    ("go", &["get", "install", "mod"]),
    ("flutter", &["pub"]),
    ("dart", &["pub"]),
];
const REMOTE_PARTS: &[&str] = &["update", "show", "prune", "set-head"];
const ACTS_OUTSIDE: &[&str] = &[
    "kill",
    "pkill",
    "killall",
    "open",
    "osascript",
    "launchctl",
    "security",
];
const PULLED: &str = "copies from a device to a place that isn't a temporary folder";
const SETTINGS: &[(&str, &str, &str)] = &[
    ("curl", "CURL_HOME", ".curlrc"),
    ("curl", "XDG_CONFIG_HOME", "curlrc"),
    ("curl", "HOME", ".curlrc"),
    ("curl", "HOME", ".config/curlrc"),
    ("wget", "WGETRC", ""),
    ("wget", "HOME", ".wgetrc"),
    ("wget", "HOME", ".netrc"),
    ("dig", "HOME", ".digrc"),
];
const STREAMS: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr"];
const HEADERS: &[&str] = &[
    "accept",
    "accept-encoding",
    "accept-language",
    "cache-control",
    "if-modified-since",
    "if-none-match",
    "pragma",
    "range",
    "referer",
    "user-agent",
];
const SHOWN: &[&str] = &[
    "content_type",
    "errormsg",
    "exitcode",
    "filename_effective",
    "http_code",
    "http_version",
    "method",
    "num_redirects",
    "redirect_url",
    "remote_ip",
    "response_code",
    "scheme",
    "size_download",
    "size_header",
    "speed_download",
    "ssl_verify_result",
    "time_appconnect",
    "time_connect",
    "time_namelookup",
    "time_pretransfer",
    "time_redirect",
    "time_starttransfer",
    "time_total",
    "url_effective",
];
const PACKAGE_OPTIONS: &[&str] = &[
    "-3",
    "-s",
    "-d",
    "-e",
    "-f",
    "-i",
    "-u",
    "-U",
    "--show-versioncode",
];
const DUMPS: &[&str] = &[
    "activity",
    "alarm",
    "battery",
    "connectivity",
    "cpuinfo",
    "display",
    "gfxinfo",
    "input",
    "jobscheduler",
    "meminfo",
    "notification",
    "package",
    "window",
    "SurfaceFlinger",
];
const DUMP_PARTS: &[&str] = &[
    "-a",
    "activities",
    "broadcasts",
    "displays",
    "intents",
    "packages",
    "permissions",
    "policy",
    "processes",
    "providers",
    "recents",
    "services",
    "top",
    "windows",
];
const LEVELS: &[&str] = &["V", "D", "I", "W", "E", "F", "S"];
const LOOKUPS: &[&str] = &[
    "+short",
    "+noall",
    "+answer",
    "+trace",
    "+nocmd",
    "+nocomments",
    "+noquestion",
    "+nostats",
    "+tcp",
    "+norecurse",
    "+dnssec",
];

const CURL: Tool = Tool::new(
    "curl",
    "qsSfLIivkNgO46",
    "omrAeHXw",
    "",
    "silent show-error fail fail-with-body location head include verbose insecure compressed globoff no-buffer no-progress-meter progress-bar ipv4 ipv6 http1.1 http2 disable remote-name retry-connrefused retry-all-errors output= max-time= connect-timeout= retry= retry-delay= retry-max-time= max-redirs= range= user-agent= referer= header= request= url= write-out=",
);
const WGET: Tool = Tool::new(
    "wget",
    "qSncv46",
    "OTtwU",
    "",
    "quiet server-response spider no-verbose no-clobber inet4-only inet6-only no-check-certificate https-only show-progress output-document= timeout= connect-timeout= read-timeout= dns-timeout= tries= wait= max-redirect= user-agent= header=",
);

pub(crate) fn settings(var: impl Fn(&str) -> Option<OsString>) -> Vec<Settings> {
    let at = |own: &(&'static str, &str, &str)| {
        let home = PathBuf::from(var(own.1).filter(|home| !home.is_empty())?);
        let path = if own.2.is_empty() {
            home
        } else {
            home.join(own.2)
        };
        Some((own.0, path))
    };
    SETTINGS.iter().filter_map(at).collect()
}

fn need(known: bool, why: &'static str) -> Ask<()> {
    known.then_some(()).ok_or(why)
}

fn number(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ".,-".contains(c))
}

fn made_of(text: &str, marks: &str) -> bool {
    let own = |c: char| c.is_ascii_alphanumeric() || marks.contains(c);
    !text.is_empty() && !text.starts_with('-') && text.chars().all(own)
}

fn file_name(text: &str) -> bool {
    !text.starts_with('.') && made_of(text, "._-+")
}

fn address(word: &str) -> Ask<&str> {
    let rest = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"))
        .ok_or(REMOTE)?;
    need(!secret_in_url(word), SECRET_URL)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let spreads = |c: char| c.is_whitespace() || c.is_control() || "{}[]\\".contains(c);
    need(made_of(host, "._-:") && !rest.contains(spreads), NOT_PLAIN)?;
    Ok(rest)
}

fn named_by(rest: &str, client: &str) -> Ask<String> {
    let path = rest.split('#').next().unwrap_or("");
    let path = match path.split_once('?') {
        Some(_) if client == "wget" => return Err(NOT_PLAIN),
        Some((path, _)) => path,
        None => path,
    };
    let name = path
        .split_once('/')
        .and_then(|(_, at)| at.rsplit('/').next());
    match name.unwrap_or("") {
        "" if client == "wget" => Ok("index.html".into()),
        name => need(file_name(name), NOT_PLAIN).map(|()| name.to_string()),
    }
}

fn header(given: &str) -> Ask<()> {
    let known = given.split_once(':').is_some_and(|(name, value)| {
        HEADERS.contains(&name.to_ascii_lowercase().as_str()) && !secret_in_url(value)
    });
    need(known && !given.contains(char::is_control), HEADER)
}

fn only_shows(format: &str) -> bool {
    let mut parts = format.split('%');
    let first = parts.next().unwrap_or("");
    let mut twice = false;
    let named = parts.all(|part| {
        if std::mem::take(&mut twice) {
            return true;
        }
        twice = part.is_empty();
        let name = part.strip_prefix('{').and_then(|part| part.split_once('}'));
        twice || name.is_some_and(|(name, _)| SHOWN.contains(&name))
    });
    named && !twice && !first.starts_with('@')
}

fn resumes(arg: &str) -> bool {
    let short = arg.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
    let first = |letters: &str| letters.chars().find(|c| "cnOTtwU".contains(*c));
    short.and_then(first) == Some('c')
}

fn fetch(name: &str, args: &[String], configured: bool) -> Ask<Vec<String>> {
    let curl = name == "curl";
    let skips = curl && matches!(args.first().map(String::as_str), Some("-q" | "--disable"));
    need(skips || !configured, OWN_SETTINGS)?;
    let joined = |arg: &String| arg.starts_with("--") && arg.contains('=');
    need(!(curl && args.iter().any(joined)), SENDS)?;
    need(curl || !args.iter().any(|arg| resumes(arg)), SENDS)?;
    let globs = vec![false; args.len()];
    let client = if curl { &CURL } else { &WGET };
    let options = client.read(args, &globs).ok_or(SENDS)?;
    let mut addresses = Vec::new();
    let mut files = Vec::new();
    let mut named = false;
    for (option, value) in &options.given {
        match *option {
            "o" | "output" | "O" | "output-document" => {
                named = true;
                files.extend((*value != "-").then(|| value.to_string()));
            }
            "A" | "U" | "user-agent" | "e" | "referer" => need(!secret_in_url(value), HEADER)?,
            "H" | "header" => header(value)?,
            "X" | "request" => need(matches!(*value, "GET" | "HEAD"), SENDS)?,
            "w" | "write-out" if curl => need(only_shows(value), SENDS)?,
            "url" => addresses.push(address(value)?),
            _ => need(number(value), SENDS)?,
        }
    }
    for at in &options.paths {
        addresses.push(address(&args[*at])?);
    }
    need(!addresses.is_empty(), SENDS)?;
    let by_address = if curl {
        options.has("O", &["remote-name"])
    } else {
        !named && !options.has("", &["spider"])
    };
    if by_address {
        for rest in addresses {
            files.push(named_by(rest, name)?);
        }
    }
    Ok(files)
}

fn dumps(rest: &[&str]) -> bool {
    let letter = |c: char| c.is_ascii_alphabetic();
    let app = |word: &str| word.contains('.') && word.starts_with(letter) && made_of(word, "._");
    match rest {
        ["-l"] => true,
        [service, parts @ ..] => {
            let known = |part: &&str| DUMP_PARTS.contains(part) || app(part);
            DUMPS.contains(service) && parts.iter().all(known)
        }
        [] => false,
    }
}

fn on_the_device(rest: &[String]) -> bool {
    let words = rest.iter().flat_map(|word| word.split(' '));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    match words.as_slice() {
        ["pm", "list", "packages", rest @ ..] => rest
            .iter()
            .all(|word| PACKAGE_OPTIONS.contains(word) || made_of(word, "._")),
        ["getprop"] => true,
        ["getprop", name] => made_of(name, "._-"),
        ["dumpsys", rest @ ..] => dumps(rest),
        _ => false,
    }
}

fn reads_the_log(rest: &[String]) -> bool {
    let mut words = rest.iter().map(String::as_str);
    let mut ends = false;
    while let Some(word) = words.next() {
        let known = match word {
            "-d" => {
                ends = true;
                true
            }
            "-s" => true,
            "-v" | "-b" => words.next().is_some_and(|value| made_of(value, ",")),
            "-t" => words.next().is_some_and(number),
            _ => match (word.strip_prefix("--pid="), word.split_once(':')) {
                (Some(id), _) => number(id),
                (None, Some((tag, level))) => {
                    (tag == "*" || made_of(tag, "._-")) && LEVELS.contains(&level)
                }
                (None, None) => made_of(word, "._-"),
            },
        };
        if !known {
            return false;
        }
    }
    ends
}

fn pulled(rest: &[String]) -> Ask<Vec<String>> {
    let (from, to) = match rest {
        [from] => (from, None),
        [from, to] => (from, Some(to)),
        _ => return Err(DEVICE),
    };
    let name = from.rsplit('/').next().unwrap_or("");
    let plain = from.starts_with('/') && made_of(from, "/._-+") && file_name(name);
    need(plain, DEVICE)?;
    Ok(match to {
        Some(to) => vec![to.clone(), format!("{}/{name}", to.trim_end_matches('/'))],
        None => vec![name.to_string()],
    })
}

fn device(args: &[String]) -> Ask<Vec<String>> {
    let mut rest = args;
    let (sub, rest) = loop {
        let (word, after) = rest.split_first().ok_or(DEVICE)?;
        match (word.as_str(), after.split_first()) {
            ("-s" | "-t", Some((id, after))) if made_of(id, "._-:") => rest = after,
            ("-d" | "-e", _) => rest = after,
            (word, _) => break (word, after),
        }
    };
    let known = match sub {
        "connect" | "pair" | "-H" | "-L" | "-P" => return Err(REMOTE),
        "pull" => return pulled(rest),
        "devices" => rest.iter().all(|word| word == "-l"),
        "version" | "get-state" => rest.is_empty(),
        "shell" => on_the_device(rest),
        "logcat" => reads_the_log(rest),
        _ => false,
    };
    need(known, DEVICE).map(|()| Vec::new())
}

fn lookup(name: &str, args: &[String], configured: bool) -> Ask<Vec<String>> {
    need(!configured, OWN_SETTINGS)?;
    let mut hosts = 0;
    let mut counted = false;
    let mut words = args.iter().map(String::as_str);
    let kind = |text: &str| made_of(text, "");
    while let Some(word) = words.next() {
        let after = |start: &str| word.strip_prefix(start).unwrap_or("");
        let known = match name {
            "ping" if word == "-c" => {
                counted = true;
                words
                    .next()
                    .is_some_and(|n| kind(n) && number(n) && n.len() < 4)
            }
            "ping" if matches!(word, "-W" | "-t" | "-i") => words.next().is_some_and(number),
            "ping" if matches!(word, "-n" | "-q" | "-o") => true,
            "dig" | "host" if word == "-t" => words.next().is_some_and(kind),
            "dig" | "host" if matches!(word, "-4" | "-6") => true,
            "dig" if word.starts_with('+') => {
                LOOKUPS.contains(&word) || number(after("+time=")) || number(after("+tries="))
            }
            "nslookup" if word.starts_with('-') => {
                kind(after("-type=")) || kind(after("-query=")) || kind(after("-q="))
            }
            _ => {
                let server = word.strip_prefix('@').filter(|_| name == "dig");
                hosts += usize::from(server.is_none());
                let host = server.unwrap_or(word);
                need(!secret_in_url(host), SECRET_URL)?;
                made_of(host, "._-:")
            }
        };
        need(known, SENDS)?;
    }
    let enough = if name == "ping" {
        counted && hosts == 1
    } else {
        hosts > 0
    };
    need(enough, SENDS).map(|()| Vec::new())
}

fn hex_files(args: &[String]) -> Option<Vec<usize>> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let mut words = args.iter().enumerate();
    while let Some((at, word)) = words.next() {
        match word.as_str() {
            "-a" | "-b" | "-e" | "-i" | "-p" | "-ps" | "-u" => {}
            "-c" | "-g" | "-l" | "-s" => {
                words.next().filter(|(_, count)| digits(count))?;
            }
            _ if word.starts_with('-') => {
                let mut valued = ["-c", "-g", "-l", "-s"].iter();
                let count = valued.find_map(|own| word.strip_prefix(own));
                count.filter(|count| digits(count))?;
            }
            _ => return (at + 1 == args.len()).then(|| vec![at]),
        }
    }
    Some(Vec::new())
}

fn files_read(step: &Plain, name: &str, args: &[String]) -> Option<Vec<String>> {
    let named = |at: Vec<usize>| -> Vec<String> { at.iter().map(|at| args[*at].clone()).collect() };
    let fed = |files: &Vec<String>| step.piped || !files.is_empty();
    match name {
        "echo" => return Some(Vec::new()),
        "tr" => return step.piped.then(Vec::new),
        "printf" => {
            let prints = |word: &String| !word.starts_with('-') && only_prints(word);
            return args.first().is_some_and(prints).then(Vec::new);
        }
        "sed" => {
            let in_place = |arg: &String| arg.starts_with("-i") || arg.starts_with("--in-place");
            let files = sed_files(args).filter(|_| !args.iter().any(in_place));
            return files.map(named).filter(fed);
        }
        "xxd" => return hex_files(args).map(named).filter(fed),
        _ => {}
    }
    let more = MORE_READERS.iter().find(|tool| tool.is(name));
    let own = more.or_else(|| tool(name).filter(|_| READERS.contains(&name)))?;
    let globs = vec![false; args.len()];
    let options = own.read(args, &globs)?;
    let files = &options.paths;
    let text = options.text.map_or("", |at| args[at].as_str());
    let folders = [
        "recursive",
        "dereference-recursive",
        "directories",
        "devices",
    ];
    let last = |at: &usize| at + 1 == args.len();
    let known = match name {
        "grep" | "egrep" | "fgrep" => !options.has("rRdD", &folders),
        "uniq" => files.first().is_none_or(last),
        "jq" => !text.is_empty() && !JQ_ACTS.iter().any(|act| text.contains(act)),
        "file" => !files.is_empty(),
        "gunzip" if !(step.piped && files.is_empty()) => {
            options.has("c", &["stdout", "to-stdout"]) && options.checked.is_empty()
        }
        _ => true,
    };
    if !known || name != "ls" && !step.piped && files.is_empty() {
        return None;
    }
    let values = options.checked.iter().map(|value| value.to_string());
    let mut found: Vec<String> = values.collect();
    found.extend(named(options.paths));
    Some(found)
}

fn may_read(file: &str, dir: &Path, place: &Place) -> Ask<()> {
    let odd = file.is_empty() || file.starts_with("/dev/") || file.starts_with("/proc/");
    need(file == "/dev/null" || !odd, NOT_PLAIN)?;
    let guarded = path_ask(Some(dir), file);
    let secret = matches!(guarded, Some(SECRET_FILE | AGENT_SETTINGS));
    need(!secret && place.may_show(&dir.join(file)), SECRET_READ)
}

fn may_change(file: &str, dir: &Path, place: &Place) -> Ask<()> {
    let own = |c: char| c.is_alphanumeric() || "/._-+,=@: ".contains(c);
    let plain = !file.is_empty() && !file.starts_with('-') && file.chars().all(own);
    need(plain, NOT_PLAIN)?;
    let inside = !file.starts_with("/dev/") && place.can_change(Some(dir), file);
    need(inside, OUTSIDE)?;
    place.path_ask(Some(dir), file).map_or(Ok(()), Err)
}

fn may_write(file: &str, dir: &Path, place: &Place) -> Ask<()> {
    may_change(file, dir, place)?;
    need(!path_starts_itself(Some(dir), file), STARTS)
}

fn enter(args: &[String], dirs: &mut Vec<PathBuf>, place: &Place) -> Ask<()> {
    let [to] = args else {
        return Err(NOT_PLAIN);
    };
    for at in 0..dirs.len() {
        may_change(to, &dirs[at], place)?;
        let moved = lexical(&dirs[at].join(to));
        if !dirs.contains(&moved) {
            dirs.push(moved);
        }
    }
    need(dirs.len() <= DIRS_MOST, NOT_PLAIN)
}

pub(crate) fn known(command: &str, place: &Place) -> Ask<()> {
    let mut dirs = vec![place.folder().ok_or(NOT_PLAIN)?.to_path_buf()];
    let mut clients = 0;
    for step in plain_steps(command).ok_or(NOT_PLAIN)? {
        let (name, args) = step.words.split_first().ok_or(NOT_PLAIN)?;
        let name = name.as_str();
        let client = CLIENTS.contains(&name);
        need(place.trusts(name), NOT_PLAIN)?;
        need(!(client && step.piped), SENDS)?;
        clients += usize::from(client);
        let configured = client && dirs.iter().any(|dir| place.has_settings(name, dir));
        let files = match name {
            "curl" | "wget" => fetch(name, args, configured)?,
            "adb" => device(args)?,
            _ if client => lookup(name, args, configured)?,
            "cd" => {
                enter(args, &mut dirs, place)?;
                Vec::new()
            }
            "mkdir" => {
                let (flag, folders) = args.split_first().ok_or(NOT_PLAIN)?;
                need(flag == "-p" && !folders.is_empty(), NOT_PLAIN)?;
                folders.to_vec()
            }
            _ => {
                for file in files_read(&step, name, args).ok_or(NOT_PLAIN)? {
                    dirs.iter()
                        .try_for_each(|dir| may_read(&file, dir, place))?;
                }
                Vec::new()
            }
        };
        let kept = |file: &&String| !STREAMS.contains(&file.as_str());
        for file in files.iter().chain(&step.writes).filter(kept) {
            dirs.iter()
                .try_for_each(|dir| may_write(file, dir, place))?;
        }
        let passing = |file: &String| dirs.iter().all(|dir| place.is_temporary(dir, file));
        need(name != "adb" || files.iter().all(passing), PULLED)?;
    }
    need(clients > 0, NOT_PLAIN)
}

type Starts<'a> = &'a dyn Fn(&str, &[String], bool) -> bool;

fn handed_on(cmd: &Command) -> Option<Command> {
    let name = name_of(cmd.words.first()?);
    if !matches!(name.as_str(), "xargs" | "parallel") {
        return None;
    }
    let valued = |word: &str| word.len() == 2 && word.ends_with(|c| "InPLsdEJRS".contains(c));
    let mut at = 1;
    while let Some(word) = cmd.words.get(at).filter(|word| word.starts_with('-')) {
        at += 1 + usize::from(valued(word));
    }
    Some(strip(&without(cmd, at)).cmd)
}

fn starts(command: &str, folder: Option<&Path>, is: Starts) -> bool {
    let own = |cmd: &Command, many: bool| {
        let head = cmd.words.split_first();
        head.is_some_and(|(head, args)| is(&name_of(head), args, many))
    };
    let behind = |cmd: &Command| {
        handed_on(cmd).is_some_and(|inner| {
            let head = inner.words.first().map(|head| name_of(head));
            let shell = head.is_some_and(|head| SHELLS.contains(&head.as_str()));
            let mut texts = inner.words.iter().skip(1);
            own(&inner, true) || shell && texts.any(|text| starts(text, folder, is))
        })
    };
    shell_loose::steps(command, folder).is_none_or(|steps| {
        steps
            .iter()
            .any(|step| own(&step.cmd, step.many) || behind(&step.cmd))
    })
}

pub(crate) fn names_client(command: &str, folder: Option<&Path>) -> bool {
    let client = |word: &String| CLIENTS.contains(&name_of(word).as_str());
    starts(command, folder, &|name, args, many| {
        CLIENTS.contains(&name) || many && args.iter().any(client)
    })
}

pub(crate) fn names_remote(command: &str, folder: Option<&Path>) -> bool {
    let socket = |word: &String| word.contains("/dev/tcp/") || word.contains("/dev/udp/");
    starts(command, folder, &|name, args, _| {
        remote(name, args) || args.iter().any(socket)
    })
}

pub(crate) fn needs_more(command: &str, folder: Option<&Path>) -> bool {
    let outside = |name: &str, args: &[String], _: bool| {
        let words = std::iter::once(name.to_string()).chain(args.iter().cloned());
        let cmd = Command {
            words: words.collect(),
            ..Command::default()
        };
        let why = command_ask(&cmd, None, None, &Check::Exact);
        let has = |parts: &[&str]| args.iter().any(|arg| parts.contains(&arg.as_str()));
        let mut fetches = FETCHES.iter().filter(|(own, _)| *own == name);
        FETCHERS.contains(&name)
            || ACTS_OUTSIDE.contains(&name)
            || fetches.any(|(_, parts)| has(parts))
            || name == "git" && has(&["remote"]) && has(REMOTE_PARTS)
            || why.is_some_and(|why| NEEDS_NETWORK.contains(&why))
    };
    names_client(command, folder)
        || names_remote(command, folder)
        || starts(command, folder, &outside)
}

pub(crate) fn connects(code: &str) -> bool {
    static NAMES: OnceLock<Option<Regex>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            Regex::new(
                r#"(?i)\b(?:urllib\.request|urllib\s+import|urllib[23]|urlopen|http\.client|requests|httpx|aiohttp|websockets?|sockets?|paramiko|ftplib|smtplib|axios|node-fetch|net/https?|net::https?|open-uri|lwp|curl|wget|adb|ssh|scp)\b|\bfetch\s*\(|(?:require\(|\bfrom|\bimport)\s*['"](?:node:)?(?:https?|net|tls|dgram)['"]"#,
            )
            .ok()
        })
        .as_ref()
        .is_none_or(|names| names.is_match(code))
}

pub(crate) fn code_connects(command: &str, folder: Option<&Path>) -> bool {
    shell_loose::steps(command, folder).is_none_or(|steps| {
        steps.iter().filter(|step| code_in(step)).any(|step| {
            let given = step.input.as_ref().and_then(|input| input.body.as_deref());
            step.cmd.words.iter().any(|word| connects(word)) || given.is_some_and(connects)
        })
    })
}

#[cfg(all(test, unix))]
#[path = "shell_network_tests.rs"]
mod tests;
