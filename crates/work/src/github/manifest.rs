use super::types::Error;
use super::write::{component, WriteTransport};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

pub const DONE_PATH: &str = "/github/app/done";
pub const START_PATH: &str = "/github/app/start";
const CODE_MAX: usize = 200;
const PEM_MAX: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerKind {
    User,
    Organization,
}

impl OwnerKind {
    pub fn name(self) -> &'static str {
        match self {
            OwnerKind::User => "user",
            OwnerKind::Organization => "organization",
        }
    }

    pub fn parse(text: &str) -> Option<OwnerKind> {
        match text.to_ascii_lowercase().as_str() {
            "user" => Some(OwnerKind::User),
            "organization" => Some(OwnerKind::Organization),
            _ => None,
        }
    }
}

pub fn valid_owner(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && !login.starts_with('-')
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn new_app_url(owner: &str, kind: OwnerKind, state: &str) -> Result<String, Error> {
    if !valid_state(state) {
        return Err(Error::Invalid("state"));
    }
    match kind {
        OwnerKind::User => Ok(format!(
            "https://github.com/settings/apps/new?state={state}"
        )),
        OwnerKind::Organization if valid_owner(owner) => Ok(format!(
            "https://github.com/organizations/{owner}/settings/apps/new?state={state}"
        )),
        OwnerKind::Organization => Err(Error::Invalid("GitHub owner")),
    }
}

pub fn install_url(slug: &str) -> String {
    format!(
        "https://github.com/apps/{}/installations/new",
        component(slug)
    )
}

pub fn permissions_url(slug: &str, owner: &str, kind: OwnerKind) -> String {
    match kind {
        OwnerKind::User => format!(
            "https://github.com/settings/apps/{}/permissions",
            component(slug)
        ),
        OwnerKind::Organization => format!(
            "https://github.com/organizations/{}/settings/apps/{}/permissions",
            component(owner),
            component(slug)
        ),
    }
}

pub fn valid_state(state: &str) -> bool {
    state.len() == 64
        && state
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn new_state() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut b = [0u8; 32];
    SystemRandom::new().fill(&mut b).ok()?;
    let out = b.iter().map(|x| format!("{x:02x}")).collect();
    b.zeroize();
    Some(out)
}

pub fn valid_code(code: &str) -> bool {
    (1..=CODE_MAX).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

pub fn form_page(action: &str, manifest: &Value, title: &str, button: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{t}</title></head><body>\
<form id=\"f\" method=\"post\" action=\"{a}\"><input type=\"hidden\" name=\"manifest\" value=\"{m}\">\
<button type=\"submit\">{b}</button></form>\
<script>document.getElementById('f').submit()</script></body></html>",
        t = escape(title),
        a = escape(action),
        m = escape(&manifest.to_string()),
        b = escape(button),
    )
}

pub struct Converted {
    pub id: String,
    pub slug: String,
    pub owner: String,
    pub owner_kind: OwnerKind,
    pub permissions: Value,
    pub pem: Zeroizing<String>,
}

impl std::fmt::Debug for Converted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Converted")
            .field("id", &self.id)
            .field("slug", &self.slug)
            .field("owner", &self.owner)
            .field("owner_kind", &self.owner_kind)
            .finish_non_exhaustive()
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

pub fn convert(transport: &dyn WriteTransport, code: &str) -> Result<Converted, Error> {
    if !valid_code(code) {
        return Err(Error::Invalid("manifest code"));
    }
    let path = format!("/app-manifests/{}/conversions", component(code));
    let mut response = transport.send("POST", &path, None, "")?;
    let status = response.status;
    let parsed: Result<Value, _> = serde_json::from_slice(&response.body);
    response.body.zeroize();
    if !(200..=299).contains(&status) {
        return Err(match status {
            404 | 410 | 422 => Error::NotFound,
            other => Error::Status(other),
        });
    }
    let mut reply = parsed.map_err(|_| Error::Unreadable("manifest conversion"))?;
    let out = read_converted(&mut reply);
    wipe(&mut reply);
    out
}

fn read_converted(reply: &mut Value) -> Result<Converted, Error> {
    let pem = match reply.get_mut("pem").map(Value::take) {
        Some(Value::String(text)) => Zeroizing::new(text),
        _ => return Err(Error::Unreadable("manifest conversion key")),
    };
    if pem.len() > PEM_MAX || !pem.trim_start().starts_with("-----BEGIN") {
        return Err(Error::Unreadable("manifest conversion key"));
    }
    let id = match &reply["id"] {
        Value::Number(n) => n.to_string(),
        _ => return Err(Error::Unreadable("manifest conversion id")),
    };
    let slug = reply["slug"]
        .as_str()
        .filter(|s| notchling_engine::organizations::github_app::valid_slug(s))
        .ok_or(Error::Unreadable("manifest conversion slug"))?
        .to_string();
    let owner = reply["owner"]["login"]
        .as_str()
        .filter(|s| valid_owner(s))
        .ok_or(Error::Unreadable("manifest conversion owner"))?
        .to_string();
    let owner_kind = reply["owner"]["type"]
        .as_str()
        .and_then(OwnerKind::parse)
        .ok_or(Error::Unreadable("manifest conversion owner"))?;
    if !notchling_engine::organizations::github_app::valid_app_id(&id) {
        return Err(Error::Unreadable("manifest conversion id"));
    }
    let permissions = match reply.get_mut("permissions").map(Value::take) {
        Some(Value::Object(map)) => Value::Object(map),
        _ => Value::Object(Default::default()),
    };
    Ok(Converted {
        id,
        slug,
        owner,
        owner_kind,
        permissions,
        pem,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub id: u64,
    pub account: String,
    pub account_kind: Option<OwnerKind>,
    pub all_repos: bool,
    pub permissions: Value,
    pub suspended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppInfo {
    pub slug: String,
    pub owner: String,
    pub owner_kind: OwnerKind,
}

pub fn app_info(transport: &dyn WriteTransport, jwt: &str) -> Result<AppInfo, Error> {
    let response = transport.send("GET", "/app", None, jwt)?;
    match response.status {
        200 => {}
        401 => return Err(Error::Status(401)),
        404 => return Err(Error::NotFound),
        other => return Err(Error::Status(other)),
    }
    let app: Value =
        serde_json::from_slice(&response.body).map_err(|_| Error::Unreadable("GitHub App"))?;
    let slug = app["slug"]
        .as_str()
        .filter(|s| notchling_engine::organizations::github_app::valid_slug(s))
        .ok_or(Error::Unreadable("GitHub App slug"))?;
    let owner = app["owner"]["login"]
        .as_str()
        .filter(|s| valid_owner(s))
        .ok_or(Error::Unreadable("GitHub App owner"))?;
    let owner_kind = app["owner"]["type"]
        .as_str()
        .and_then(OwnerKind::parse)
        .ok_or(Error::Unreadable("GitHub App owner"))?;
    Ok(AppInfo {
        slug: slug.to_string(),
        owner: owner.to_string(),
        owner_kind,
    })
}

pub const INSTALLATION_PAGES: usize = 5;

pub fn installations(
    transport: &dyn WriteTransport,
    jwt: &str,
) -> Result<Vec<Installation>, Error> {
    let mut out = Vec::new();
    for page in 1..=INSTALLATION_PAGES {
        let path = if page == 1 {
            "/app/installations?per_page=100".to_string()
        } else {
            format!("/app/installations?per_page=100&page={page}")
        };
        let response = transport.send("GET", &path, None, jwt)?;
        match response.status {
            200 => {}
            401 => return Err(Error::Status(401)),
            404 => return Err(Error::NotFound),
            other => return Err(Error::Status(other)),
        }
        let list: Value = serde_json::from_slice(&response.body)
            .map_err(|_| Error::Unreadable("GitHub App installations"))?;
        let items = list
            .as_array()
            .ok_or(Error::Unreadable("GitHub App installations"))?;
        out.extend(items.iter().filter_map(|item| {
            let id = item["id"].as_u64().filter(|id| *id != 0)?;
            let account = item["account"]["login"]
                .as_str()
                .filter(|s| valid_owner(s))?;
            Some(Installation {
                id,
                account: account.to_string(),
                account_kind: item["account"]["type"].as_str().and_then(OwnerKind::parse),
                all_repos: item["repository_selection"].as_str() == Some("all"),
                permissions: item["permissions"].clone(),
                suspended: !item["suspended_at"].is_null(),
            })
        }));
        if items.len() < 100 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "tests_manifest.rs"]
mod tests;
