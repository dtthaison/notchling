use std::path::Path;

pub const CODESIGN: &str = "/usr/bin/codesign";
pub const SECURITY: &str = "/usr/bin/security";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub hash: String,
    pub name: String,
}

pub fn describe_argv(app: &Path) -> Vec<String> {
    vec![
        CODESIGN.to_string(),
        "-dv".to_string(),
        app.to_string_lossy().into_owned(),
    ]
}

pub fn verify_argv(app: &Path) -> Vec<String> {
    vec![
        CODESIGN.to_string(),
        "--verify".to_string(),
        "--deep".to_string(),
        "--strict".to_string(),
        app.to_string_lossy().into_owned(),
    ]
}

pub fn same_team(
    installed: Option<&str>,
    staged: Option<&str>,
    release: Option<&str>,
) -> Result<(), String> {
    let Some(want) = release.or(installed) else {
        return Err("the installed Notchling has no team signature to match".into());
    };
    match staged {
        Some(team) if team == want => Ok(()),
        Some(_) => Err("the update is signed by another team".into()),
        None => Err("the update has no team signature".into()),
    }
}

pub fn identities_argv() -> Vec<String> {
    [SECURITY, "find-identity", "-v", "-p", "codesigning"]
        .map(str::to_string)
        .to_vec()
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
        .map(str::trim)
}

pub fn team_of(describe: &str) -> Option<String> {
    let team = field(describe, "TeamIdentifier")?;
    let real =
        !team.is_empty() && team != "not set" && team.bytes().all(|b| b.is_ascii_alphanumeric());
    real.then(|| team.to_string())
}

pub fn authority_of(describe: &str) -> Option<String> {
    field(describe, "Authority")
        .filter(|a| !a.is_empty())
        .map(str::to_string)
}

pub fn identities(listing: &str) -> Vec<Identity> {
    listing
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.trim().split_once(") ")?;
            let (hash, name) = rest.split_once(' ')?;
            let name = name.trim().strip_prefix('"')?.strip_suffix('"')?;
            let hex = hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
            (hex && !name.is_empty()).then(|| Identity {
                hash: hash.to_ascii_uppercase(),
                name: name.to_string(),
            })
        })
        .collect()
}

pub fn pick(describe: &str, listing: &str) -> Option<Identity> {
    team_of(describe)?;
    let authority = authority_of(describe)?;
    identities(listing)
        .into_iter()
        .find(|i| i.name == authority)
}

fn sign_argv(identity: &str, identifier: Option<&str>, path: &Path) -> Vec<String> {
    let mut argv: Vec<String> = [
        CODESIGN,
        "--force",
        "--options",
        "runtime",
        "--timestamp=none",
        "--preserve-metadata=entitlements,requirements,flags",
        "--sign",
        identity,
    ]
    .map(str::to_string)
    .to_vec();
    if let Some(id) = identifier {
        argv.push("--identifier".to_string());
        argv.push(id.to_string());
    }
    argv.push(path.to_string_lossy().into_owned());
    argv
}

pub fn sign_calls(app: &Path, identity: &str) -> Vec<Vec<String>> {
    let contents = app.join("Contents");
    vec![
        sign_argv(
            identity,
            Some("dev.notchling.daemon"),
            &contents.join("MacOS").join("notchling"),
        ),
        sign_argv(
            identity,
            Some("dev.notchling.ptyhost"),
            &contents.join("Helpers").join("notchling-ptyhost"),
        ),
        sign_argv(
            identity,
            Some("dev.notchling.embed"),
            &contents.join("Helpers").join("notchling-embed"),
        ),
        sign_argv(identity, None, app),
    ]
}
