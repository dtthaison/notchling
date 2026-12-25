use crate::auto_hard_ask::{forms, secret_in_url};
use crate::auto_shell::{name_of, INLINE, NOT_PLAIN, REMOTE, SENDS};
use crate::shell_confined::Place;
use crate::shell_loose::{Step, READS, WRITES};
use crate::shell_options::{tool, Tool};
use crate::shell_writes::writes_in;

pub(crate) const SENDS_LOGIN: &str = "sends a header that may hold a secret";

const CLIENTS: &[&str] = &["curl", "wget", "adb", "dig", "host", "nslookup"];
const ADDRESS_ONLY: &[&str] = &["http", "https", "xh", "xhs", "aria2c"];
const LOCAL: &[&str] = &[
    "echo", "printf", "test", "[", ":", "true", "false", "seq", "sleep", "tr", "basename",
    "dirname", "which", "type", "date", "cd", "pwd", "exit", "export", "read", "find", "cp", "mv",
    "mkdir", "touch", "tee", "rm", "set", "unset", "break", "continue", "wait",
];
const LOGIN_HEADERS: &[&str] = &[
    "auth",
    "token",
    "key",
    "secret",
    "cookie",
    "session",
    "pass",
    "cred",
    "signature",
];
const AWKS: &[&str] = &["awk", "gawk", "mawk", "nawk"];
const AWK_STARTS: &[&str] = &["system(", "system (", "getline", "/inet", "|"];
const DEVICE_ACTS: &[&str] = &[
    "push",
    "sync",
    "sideload",
    "install",
    "install-multiple",
    "install-multi-package",
    "uninstall",
    "restore",
    "reboot",
    "remount",
    "root",
    "clear",
    "rm",
    "put",
    "delete",
    "disable-user",
];
const SOCKETS: &[&str] = &["/dev/tcp/", "/dev/udp/"];

const CURL: Tool = Tool::new(
    "curl",
    "sSfLIivkOJRNgjlqZ#",
    "omAerwHXyYCzDc",
    "",
    "silent show-error fail fail-early fail-with-body location head include verbose insecure remote-name remote-name-all remote-header-name remote-time compressed globoff no-buffer no-progress-meter progress-bar parallel parallel-immediate path-as-is ipv4 ipv6 http1.0 http1.1 http2 http3 tlsv1 tlsv1.2 tlsv1.3 create-dirs disable retry-connrefused retry-all-errors raw output= output-dir= max-time= connect-timeout= retry= retry-delay= retry-max-time= user-agent~ referer~ range= write-out~ header~ request~ url~ max-redirs= max-filesize= limit-rate= dump-header= parallel-max= resolve~ speed-limit= speed-time= stderr=",
);
const WGET: Tool = Tool::new(
    "wget",
    "qSNcvndHrkpEx#",
    "OPoaTtwUQlADR",
    "",
    "quiet server-response spider no-check-certificate timestamping continue verbose no-verbose recursive page-requisites convert-links no-parent no-clobber no-directories content-disposition inet4-only inet6-only https-only show-progress output-document= directory-prefix= output-file= append-output= timeout= connect-timeout= read-timeout= dns-timeout= tries= wait= user-agent~ level= accept= reject= domains= max-redirect= header~ progress= compression=",
);

fn local(name: &str) -> bool {
    LOCAL.contains(&name) || tool(name).is_some()
}

fn web_address(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    let scheme = lower.split_once("://").map(|(scheme, _)| scheme);
    !lower.starts_with("file:") && scheme.is_none_or(|s| matches!(s, "http" | "https"))
}

fn header_ask(header: &str) -> Option<&'static str> {
    if header.starts_with('@') {
        return Some(SENDS);
    }
    let (name, value) = header.split_once([':', ';']).unwrap_or((header, ""));
    let name = name.to_ascii_lowercase();
    let login = LOGIN_HEADERS.iter().any(|word| name.contains(word));
    (login || secret_in_url(value)).then_some(SENDS_LOGIN)
}

fn fetch_ask(client: &Tool, step: &Step, args: &[String]) -> Option<&'static str> {
    if !step.cmd.env.is_empty() {
        return Some(NOT_PLAIN);
    }
    let globs = step.cmd.glob.get(1..).unwrap_or(&[]);
    let Some(options) = client.read(args, globs) else {
        return Some(SENDS);
    };
    let given = options.given.iter().find_map(|(name, value)| match *name {
        "H" | "header" => header_ask(value),
        "w" | "write-out" => value.starts_with('@').then_some(SENDS),
        "url" => (!web_address(value)).then_some(REMOTE),
        _ => None,
    });
    let other = |at: &usize| args.get(*at).is_none_or(|word| !web_address(word));
    given.or_else(|| options.paths.iter().any(other).then_some(REMOTE))
}

fn awk_starts_more(args: &[String]) -> bool {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "-F" {
            words.next();
        } else if !word.starts_with("-F") {
            let word = word.replace("||", " ");
            if AWK_STARTS.iter().any(|start| word.contains(start)) {
                return true;
            }
        }
    }
    false
}

fn step_ask(step: &Step) -> Option<&'static str> {
    let (head, args) = step.cmd.words.split_first()?;
    if matches!(head.as_str(), WRITES | READS) {
        let socket = |word: &String| SOCKETS.iter().any(|start| word.starts_with(start));
        return args.iter().any(socket).then_some(REMOTE);
    }
    let name = name_of(head);
    let name = name.as_str();
    if AWKS.contains(&name) && awk_starts_more(args) {
        return Some(INLINE);
    }
    if local(name) {
        return None;
    }
    if step.many || args.iter().any(|arg| arg.contains('$')) {
        return Some(NOT_PLAIN);
    }
    match name {
        "curl" => fetch_ask(&CURL, step, args),
        "wget" => fetch_ask(&WGET, step, args),
        "openssl" => args
            .first()
            .is_some_and(|sub| sub.starts_with("s_"))
            .then_some(REMOTE),
        _ if ADDRESS_ONLY.contains(&name) => {
            let address = |arg: &String| arg.contains("://") && web_address(arg);
            (!args.iter().all(address)).then_some(SENDS)
        }
        _ => None,
    }
}

pub(crate) fn ask(steps: &[Step]) -> Option<&'static str> {
    steps.iter().find_map(step_ask)
}

pub(crate) fn acts_on_a_device(steps: &[Step]) -> bool {
    let apart = |c: char| c.is_whitespace() || ";|&()'\"`".contains(c);
    steps.iter().any(|step| {
        let Some((head, args)) = step.cmd.words.split_first() else {
            return false;
        };
        name_of(head) == "adb"
            && args
                .iter()
                .flat_map(|arg| arg.split(apart))
                .any(|word| DEVICE_ACTS.contains(&word))
    })
}

fn stays(step: &Step, place: &Place) -> bool {
    let dir = step.dir.as_deref();
    let written = match step.cmd.words.split_first() {
        Some((head, to)) if head == WRITES => to.iter().flat_map(|to| forms(dir, to)).collect(),
        _ => writes_in("", &step.cmd, dir, None),
    };
    written
        .iter()
        .filter(|to| to.starts_with('/') && *to != "/dev/null")
        .all(|to| place.can_change(dir, to))
}

pub(crate) fn is_all_it_needs(steps: &[Step], place: &Place) -> bool {
    let mut clients = 0;
    let known = steps.iter().all(|step| {
        let Some(head) = step.cmd.words.first() else {
            return true;
        };
        let name = name_of(head);
        let client = CLIENTS.contains(&name.as_str());
        clients += usize::from(client);
        client || matches!(head.as_str(), WRITES | READS) || local(&name)
    });
    known && clients > 0 && steps.iter().all(|step| stays(step, place))
}

#[cfg(all(test, unix))]
#[path = "shell_network_tests.rs"]
mod tests;
