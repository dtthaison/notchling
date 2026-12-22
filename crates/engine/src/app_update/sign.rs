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

pub fn same_team(release: Option<&str>, staged: Option<&str>) -> Result<(), String> {
    let Some(want) = release else {
        return Ok(());
    };
    if staged == Some(want) {
        Ok(())
    } else {
        Err("the update is signed by another team".into())
    }
}

#[cfg(target_os = "macos")]
fn satisfies(pid: u32, requirement: &str) -> bool {
    use security_framework::os::macos::code_signing::{
        Flags, GuestAttributes, SecCode, SecRequirement,
    };
    let (Ok(pid), Ok(requirement)) = (i32::try_from(pid), requirement.parse::<SecRequirement>())
    else {
        return false;
    };
    let mut guest = GuestAttributes::new();
    guest.set_pid(pid);
    SecCode::copy_guest_with_attribues(None, &guest, Flags::NONE)
        .and_then(|code| code.check_validity(Flags::NONE, &requirement))
        .is_ok()
}

#[cfg(target_os = "macos")]
pub fn runs_signed_by(pid: u32, team: &str, identifier: &str) -> bool {
    let requirement = format!(
        "anchor apple generic and certificate leaf[subject.OU] = \"{team}\" \
         and identifier \"{identifier}\""
    );
    satisfies(pid, &requirement)
}

#[cfg(not(target_os = "macos"))]
pub fn runs_signed_by(_pid: u32, _team: &str, _identifier: &str) -> bool {
    true
}

#[cfg(all(test, target_os = "macos"))]
mod running_tests {
    use super::{runs_signed_by, satisfies};

    #[test]
    fn a_running_process_is_checked_against_its_signature() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .expect("sleep");
        let apple = satisfies(
            child.id(),
            "anchor apple and identifier \"com.apple.sleep\"",
        );
        let other = runs_signed_by(child.id(), "2DC432GLL2", "codex");
        let unsigned_by_them = runs_signed_by(std::process::id(), "2DC432GLL2", "codex");
        child.kill().expect("kill");
        child.wait().expect("wait");
        assert!(apple);
        assert!(!other);
        assert!(!unsigned_by_them);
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
        "--preserve-metadata=entitlements,flags",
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
