use crate::auto_hard_ask::{secret_in_url, SECRET_URL};
use crate::auto_shell::{name_of, NOT_PLAIN, REMOTE, SENDS};
use crate::shell_confined::Place;
use crate::shell_loose;
use crate::shell_options::{tool, Tool};
use crate::shell_plain::{plain_steps, Plain};
use crate::shell_reads::{only_prints, JQ_ACTS};
use crate::shell_sed::sed_files;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(crate) type Settings = (&'static str, PathBuf);

type Ask<T> = Result<T, &'static str>;

pub(crate) const HEADER: &str = "sends a header that may hold a secret or change what is done";
pub(crate) const DEVICE: &str = "may change something on a device";
pub(crate) const OUTSIDE: &str = "writes outside the project and temporary folders";
pub(crate) const OWN_SETTINGS: &str = "may take options from a settings file of its own";

const CLIENTS: &[&str] = &["curl", "wget", "adb", "dig", "host", "nslookup", "ping"];
const READERS: &[&str] = &[
    "cat", "head", "tail", "grep", "egrep", "fgrep", "sort", "uniq", "wc", "cut", "jq", "ls",
    "file",
];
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
    "quiet server-response spider no-verbose no-clobber continue inet4-only inet6-only no-check-certificate https-only show-progress output-document= timeout= connect-timeout= read-timeout= dns-timeout= tries= wait= max-redirect= user-agent= header=",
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

fn fetch(name: &str, args: &[String], place: &Place) -> Ask<Vec<String>> {
    let curl = name == "curl";
    let skips = curl && matches!(args.first().map(String::as_str), Some("-q" | "--disable"));
    need(skips || !place.has_settings(name), OWN_SETTINGS)?;
    let joined = |arg: &String| arg.starts_with("--") && arg.contains('=');
    need(!(curl && args.iter().any(joined)), SENDS)?;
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

fn lookup(name: &str, args: &[String], place: &Place) -> Ask<Vec<String>> {
    need(!place.has_settings(name), OWN_SETTINGS)?;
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

fn same(file: &str) -> &str {
    file.strip_prefix("./").unwrap_or(file)
}

fn only_text(step: &Plain, name: &str, args: &[String], made: &[String]) -> bool {
    let own = |at: &usize| made.iter().any(|file| file == same(&args[*at]));
    match name {
        "echo" => return true,
        "tr" => return step.piped,
        "printf" => {
            let prints = |word: &String| !word.starts_with('-') && only_prints(word);
            return args.first().is_some_and(prints);
        }
        "sed" => {
            let in_place = |arg: &String| arg.starts_with("-i") || arg.starts_with("--in-place");
            let files = sed_files(args).filter(|_| !args.iter().any(in_place));
            let known =
                |files: Vec<usize>| (step.piped || !files.is_empty()) && files.iter().all(own);
            return files.is_some_and(known);
        }
        _ if !READERS.contains(&name) => return false,
        _ => {}
    }
    let globs = vec![false; args.len()];
    let Some(options) = tool(name).and_then(|tool| tool.read(args, &globs)) else {
        return false;
    };
    let files = &options.paths;
    let text = options.text.map_or("", |at| args[at].as_str());
    let folders = [
        "recursive",
        "dereference-recursive",
        "directories",
        "devices",
    ];
    let known = match name {
        "grep" | "egrep" | "fgrep" => !options.has("rRdD", &folders),
        "uniq" => files.len() < 2,
        "jq" => !text.is_empty() && !JQ_ACTS.iter().any(|act| text.contains(act)),
        "ls" | "file" => !files.is_empty(),
        _ => true,
    };
    known && (step.piped || !files.is_empty()) && files.iter().all(own)
}

fn may_write(file: &str, place: &Place) -> Ask<()> {
    let own = |c: char| c.is_alphanumeric() || "/._-+,=@: ".contains(c);
    let plain = !file.is_empty() && !file.starts_with('-') && file.chars().all(own);
    need(plain, NOT_PLAIN)?;
    let inside = !file.starts_with("/dev/") && place.can_change(place.folder(), file);
    need(inside, OUTSIDE)?;
    place.path_ask(place.folder(), file).map_or(Ok(()), Err)
}

pub(crate) fn known(command: &str, place: &Place) -> Ask<()> {
    need(place.folder().is_some(), NOT_PLAIN)?;
    let mut made: Vec<String> = Vec::new();
    let mut clients = 0;
    for step in plain_steps(command).ok_or(NOT_PLAIN)? {
        let (name, args) = step.words.split_first().ok_or(NOT_PLAIN)?;
        let name = name.as_str();
        let client = CLIENTS.contains(&name);
        need(place.trusts(name), NOT_PLAIN)?;
        need(!(client && step.piped), SENDS)?;
        clients += usize::from(client);
        let files = match name {
            "curl" | "wget" => fetch(name, args, place)?,
            "adb" => device(args)?,
            _ if client => lookup(name, args, place)?,
            _ => {
                need(only_text(&step, name, args, &made), NOT_PLAIN)?;
                Vec::new()
            }
        };
        for file in files.iter().chain(&step.writes) {
            if !STREAMS.contains(&file.as_str()) {
                may_write(file, place)?;
                made.push(same(file).to_string());
            }
        }
    }
    need(clients > 0, NOT_PLAIN)
}

pub(crate) fn names_client(command: &str, folder: Option<&Path>) -> bool {
    let client = |word: &String| CLIENTS.contains(&name_of(word).as_str());
    shell_loose::steps(command, folder).is_none_or(|steps| {
        steps.iter().any(|step| {
            let words = &step.cmd.words;
            words.first().is_some_and(client) || step.many && words.iter().any(client)
        })
    })
}

#[cfg(all(test, unix))]
#[path = "shell_network_tests.rs"]
mod tests;
