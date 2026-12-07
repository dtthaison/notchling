use std::fmt;

const MAX_URL: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Scp,
    Ssh,
    Https,
    Http,
    Git,
    File,
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlProblem {
    Empty,
    TooLong,
    BadCharacter,
    StartsWithDash,
    Transport,
    Scheme,
    NotAnAddress,
    Host,
    Port,
    EmptyPath,
}

impl fmt::Display for UrlProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            UrlProblem::Empty => "the address is empty",
            UrlProblem::TooLong => "the address is too long",
            UrlProblem::BadCharacter => "the address has a space or a control character",
            UrlProblem::StartsWithDash => "the address starts with a dash",
            UrlProblem::Transport => "the address names a git helper, not a place",
            UrlProblem::Scheme => "the address uses a scheme Notchling doesn't clone from",
            UrlProblem::NotAnAddress => "that isn't a git address",
            UrlProblem::Host => "the host in the address isn't one Notchling accepts",
            UrlProblem::Port => "the port in the address isn't a number",
            UrlProblem::EmptyPath => "the address has no repository path",
        };
        f.write_str(text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteUrl {
    pub scheme: Scheme,
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    had_secret: bool,
}

fn host_chars_ok(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':'))
}

fn split_host_port(authority: &str) -> Result<(String, Option<u16>), UrlProblem> {
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let end = inner.find(']').ok_or(UrlProblem::Host)?;
        let host = &authority[..end + 2];
        let rest = &authority[end + 2..];
        match rest.strip_prefix(':') {
            Some(p) => (host, Some(p)),
            None if rest.is_empty() => (host, None),
            None => return Err(UrlProblem::Host),
        }
    } else {
        match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().map_err(|_| UrlProblem::Port)?),
        None => None,
    };
    let host = host.to_ascii_lowercase();
    if !host_chars_ok(&host) {
        return Err(UrlProblem::Host);
    }
    Ok((host, port))
}

fn is_helper(raw: &str) -> bool {
    let head = raw.split('/').next().unwrap_or("");
    match head.find("::") {
        Some(at) => {
            at > 0
                && head[..at]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        }
        None => false,
    }
}

fn user_of(userinfo: &str, secret: &mut bool) -> Option<String> {
    if userinfo.contains(':') {
        *secret = true;
        return None;
    }
    (!userinfo.is_empty()).then(|| userinfo.to_string())
}

impl RemoteUrl {
    pub fn parse(raw: &str) -> Result<RemoteUrl, UrlProblem> {
        if raw.is_empty() {
            return Err(UrlProblem::Empty);
        }
        if raw.len() > MAX_URL {
            return Err(UrlProblem::TooLong);
        }
        if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(UrlProblem::BadCharacter);
        }
        if raw.starts_with('-') {
            return Err(UrlProblem::StartsWithDash);
        }
        if is_helper(raw) {
            return Err(UrlProblem::Transport);
        }
        if let Some((scheme, rest)) = raw.split_once("://") {
            return Self::parse_url(&scheme.to_ascii_lowercase(), rest);
        }
        if raw.starts_with('/') {
            return Ok(RemoteUrl {
                scheme: Scheme::Path,
                user: None,
                host: String::new(),
                port: None,
                path: raw.to_string(),
                had_secret: false,
            });
        }
        Self::parse_scp(raw)
    }

    fn parse_url(scheme: &str, rest: &str) -> Result<RemoteUrl, UrlProblem> {
        let scheme = match scheme {
            "ssh" | "git+ssh" | "ssh+git" => Scheme::Ssh,
            "https" => Scheme::Https,
            "http" => Scheme::Http,
            "git" => Scheme::Git,
            "file" => Scheme::File,
            _ => return Err(UrlProblem::Scheme),
        };
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, ""),
        };
        let mut secret = false;
        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        let user = match (scheme, userinfo) {
            (Scheme::Https | Scheme::Http, Some(_)) => {
                secret = true;
                None
            }
            (_, Some(u)) => user_of(u, &mut secret),
            (_, None) => None,
        };
        if scheme == Scheme::File {
            let host = hostport.to_ascii_lowercase();
            if !(host.is_empty() || host == "localhost") {
                return Err(UrlProblem::Host);
            }
            if path.is_empty() {
                return Err(UrlProblem::EmptyPath);
            }
            return Ok(RemoteUrl {
                scheme,
                user: None,
                host: String::new(),
                port: None,
                path: path.to_string(),
                had_secret: secret,
            });
        }
        let (host, port) = split_host_port(hostport)?;
        if path.trim_matches('/').is_empty() {
            return Err(UrlProblem::EmptyPath);
        }
        Ok(RemoteUrl {
            scheme,
            user,
            host,
            port,
            path: path.to_string(),
            had_secret: secret,
        })
    }

    fn parse_scp(raw: &str) -> Result<RemoteUrl, UrlProblem> {
        let head_end = raw.find('/').unwrap_or(raw.len());
        let head = &raw[..head_end];
        let mut secret = false;
        let at = head
            .match_indices('@')
            .rev()
            .map(|(at, _)| at)
            .find(|at| raw[at + 1..].contains(':'));
        let (user, rest) = match at {
            Some(at) => (user_of(&raw[..at], &mut secret), &raw[at + 1..]),
            None => (None, raw),
        };
        let colon = if rest.starts_with('[') {
            rest.find(']')
                .and_then(|end| rest[end..].find(':').map(|c| c + end))
        } else {
            rest.find(':')
        };
        let Some(colon) = colon else {
            return Err(UrlProblem::NotAnAddress);
        };
        let (host_text, path) = (&rest[..colon], &rest[colon + 1..]);
        if rest[..colon].contains('/') {
            return Err(UrlProblem::NotAnAddress);
        }
        if path.is_empty() || path.starts_with(':') {
            return Err(UrlProblem::EmptyPath);
        }
        let host = host_text.to_ascii_lowercase();
        if !host_chars_ok(&host) || host.contains(':') && !host.starts_with('[') {
            return Err(UrlProblem::Host);
        }
        Ok(RemoteUrl {
            scheme: Scheme::Scp,
            user,
            host,
            port: None,
            path: path.to_string(),
            had_secret: secret,
        })
    }

    pub fn had_secret(&self) -> bool {
        self.had_secret
    }

    fn hostport(&self) -> String {
        match self.port {
            Some(p) => format!("{}:{p}", self.host),
            None => self.host.clone(),
        }
    }

    fn trimmed_path(&self) -> String {
        let mut path = self.path.trim_matches('/');
        if let Some(stripped) = path.strip_suffix(".git") {
            path = stripped;
        }
        path.trim_end_matches('/').to_string()
    }

    pub fn clean(&self) -> String {
        let user = self
            .user
            .as_deref()
            .map(|u| format!("{u}@"))
            .unwrap_or_default();
        match self.scheme {
            Scheme::Scp => format!("{user}{}:{}", self.host, self.path),
            Scheme::Ssh => format!("ssh://{user}{}{}", self.hostport(), self.path),
            Scheme::Https => format!("https://{}{}", self.hostport(), self.path),
            Scheme::Http => format!("http://{}{}", self.hostport(), self.path),
            Scheme::Git => format!("git://{user}{}{}", self.hostport(), self.path),
            Scheme::File => format!("file://{}", self.path),
            Scheme::Path => self.path.clone(),
        }
    }

    pub fn display(&self) -> String {
        match self.scheme {
            Scheme::File | Scheme::Path => self.path.clone(),
            _ => format!("{}/{}", self.hostport(), self.trimmed_path()),
        }
    }

    pub fn key(&self) -> String {
        match self.scheme {
            Scheme::File | Scheme::Path => self.trimmed_path().to_lowercase(),
            _ => format!("{}/{}", self.hostport(), self.trimmed_path()).to_lowercase(),
        }
    }

    pub fn reaches_over_network(&self) -> bool {
        !matches!(self.scheme, Scheme::File | Scheme::Path)
    }
}
