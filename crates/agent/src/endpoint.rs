use crate::secrets::{Env, Secret};
use notchling_engine::providers::http_stream::Url;
use notchling_engine::vault::entry::{default_vars, prefix, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostClass {
    Loopback,
    Tailscale,
    Private,
    Public,
}

pub fn classify(host: &str) -> HostClass {
    let host = host.trim_matches(['[', ']']).to_lowercase();
    if host == "localhost" || host == "::1" || host.ends_with(".localhost") {
        return HostClass::Loopback;
    }
    if host.ends_with(".ts.net") {
        return HostClass::Tailscale;
    }
    let parts: Vec<u8> = host.split('.').filter_map(|p| p.parse().ok()).collect();
    if parts.len() == 4 && host.split('.').count() == 4 {
        return match (parts[0], parts[1]) {
            (127, _) => HostClass::Loopback,
            (100, 64..=127) => HostClass::Tailscale,
            (10, _) | (192, 168) => HostClass::Private,
            (172, 16..=31) => HostClass::Private,
            _ => HostClass::Public,
        };
    }
    HostClass::Public
}

pub struct Via(pub std::sync::Arc<dyn notchling_engine::providers::http_stream::HttpStream>);

impl std::fmt::Debug for Via {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Via(..)")
    }
}

#[derive(Debug)]
pub struct Endpoint {
    pub name: String,
    pub base: String,
    pub key: Option<Secret>,
    pub key_host: Option<String>,
    pub allow_http: bool,
    pub via: Option<Via>,
}

impl Endpoint {
    pub fn from_vault(name: &str, env: &mut dyn Env, allow_http: bool) -> Result<Endpoint, String> {
        let (_, token_var) = default_vars(name, Kind::Token);
        let url_var = format!("{}_URL", prefix(name));
        let token = env.get(&token_var).filter(|t| !t.is_empty());
        let url = env.get(&url_var).filter(|u| !u.trim().is_empty());
        env.remove(&token_var);
        env.remove(&url_var);
        let Some(token) = token else {
            return Err(format!(
                "No key for {name} in the environment: run it as notchling secret {name} -- notchling agent ..."
            ));
        };
        let key = Secret::new(token);
        let Some(url) = url else {
            return Err(format!(
                "The Vault entry {name} has no URL: save the endpoint's base address (https://host/v1) in it"
            ));
        };
        Endpoint::from_entry(name, &url, key, allow_http)
    }

    pub fn from_entry(
        name: &str,
        url: &str,
        key: Secret,
        allow_http: bool,
    ) -> Result<Endpoint, String> {
        let mut endpoint = Endpoint {
            name: name.to_string(),
            base: String::new(),
            key: Some(key),
            key_host: None,
            allow_http,
            via: None,
        };
        endpoint.set_base(url)?;
        endpoint.key_host = Some(Url::parse(&endpoint.base)?.host);
        endpoint.check_policy()?;
        Ok(endpoint)
    }

    pub fn check_url(name: &str, url: &str, allow_http: bool) -> Result<(), String> {
        Endpoint::from_entry(name, url, Secret::new("x".into()), allow_http).map(|_| ())
    }

    pub fn keyless(url: &str) -> Result<Endpoint, String> {
        let mut endpoint = Endpoint {
            name: "local".into(),
            base: String::new(),
            key: None,
            key_host: None,
            allow_http: true,
            via: None,
        };
        endpoint.set_base(url)?;
        endpoint.check_policy()?;
        Ok(endpoint)
    }

    pub fn saved(name: &str, url: &str, key: Option<Secret>) -> Result<Endpoint, String> {
        let mut endpoint = Endpoint {
            name: name.to_string(),
            base: String::new(),
            key,
            key_host: None,
            allow_http: true,
            via: None,
        };
        endpoint.set_base(url)?;
        endpoint.key_host = Some(Url::parse(&endpoint.base)?.host);
        endpoint.check_policy()?;
        Ok(endpoint)
    }

    pub fn normalized(url: &str, keyed: bool) -> Result<String, String> {
        let key = keyed.then(|| Secret::new("x".into()));
        Endpoint::saved("check", url, key).map(|e| e.base)
    }

    pub fn host(&self) -> String {
        Url::parse(&self.base).map(|u| u.host).unwrap_or_default()
    }

    fn set_base(&mut self, url: &str) -> Result<(), String> {
        let parsed = Url::parse(url.trim())?;
        let scheme = if parsed.https { "https" } else { "http" };
        let host = if parsed.host.contains(':') {
            format!("[{}]", parsed.host)
        } else {
            parsed.host.clone()
        };
        let path = parsed.path.trim_end_matches('/');
        let default = if parsed.https { 443 } else { 80 };
        self.base = if parsed.port == default {
            format!("{scheme}://{host}{path}")
        } else {
            format!("{scheme}://{host}:{}{path}", parsed.port)
        };
        Ok(())
    }

    fn check_policy(&self) -> Result<(), String> {
        let url = Url::parse(&self.base)?;
        if url.https {
            return Ok(());
        }
        let class = classify(&url.host);
        if !self.allow_http {
            return Err(format!(
                "{} is plain http: add --allow-http if you mean it",
                self.base
            ));
        }
        if class == HostClass::Public {
            return Err(format!(
                "Plain http is only for this Mac, your network and Tailscale, not {}",
                url.host
            ));
        }
        if self.key.is_some() && !matches!(class, HostClass::Loopback | HostClass::Tailscale) {
            return Err(format!(
                "A key goes over plain http only to this Mac or Tailscale, not {}",
                url.host
            ));
        }
        Ok(())
    }

    pub fn is_https(&self) -> bool {
        self.base.starts_with("https://")
    }

    pub fn is_loopback(&self) -> bool {
        Url::parse(&self.base).is_ok_and(|u| classify(&u.host) == HostClass::Loopback)
    }

    pub fn is_local(&self) -> bool {
        Url::parse(&self.base).is_ok_and(|u| classify(&u.host) != HostClass::Public)
    }

    pub fn url_for(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    pub fn auth_for(&self, url: &str) -> Result<Vec<(String, String)>, String> {
        let Some(key) = &self.key else {
            return Ok(Vec::new());
        };
        let host = Url::parse(url)?.host;
        match &self.key_host {
            Some(bound) if *bound == host => {}
            Some(bound) => return Err(format!("This key belongs to {bound}")),
            None => return Err("This key has no host to belong to".into()),
        }
        Ok(vec![(
            "Authorization".into(),
            format!("Bearer {}", key.expose()),
        )])
    }

    pub fn secrets(&self) -> Vec<&str> {
        self.key.iter().map(Secret::expose).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MapEnv;

    fn env(token: Option<&str>, url: Option<&str>) -> MapEnv {
        let mut m = MapEnv::default();
        if let Some(t) = token {
            m.0.insert("OPENROUTER_TOKEN".into(), t.into());
        }
        if let Some(u) = url {
            m.0.insert("OPENROUTER_URL".into(), u.into());
        }
        m.0.insert("PATH".into(), "/usr/bin".into());
        m
    }

    #[test]
    fn the_key_is_read_once_and_removed_from_the_environment() {
        let mut e = env(Some("sk-abc"), Some("https://openrouter.ai/api/v1/"));
        let ep = Endpoint::from_vault("openrouter", &mut e, false).unwrap();
        assert_eq!(ep.base, "https://openrouter.ai/api/v1");
        assert!(e.get("OPENROUTER_TOKEN").is_none() && e.get("OPENROUTER_URL").is_none());
        assert!(e.get("PATH").is_some());
        let auth = ep
            .auth_for("https://openrouter.ai/api/v1/chat/completions")
            .unwrap();
        assert_eq!(auth[0].1, "Bearer sk-abc");
    }

    #[test]
    fn a_key_goes_only_to_the_host_of_its_entry() {
        let mut e = env(Some("sk-abc"), Some("https://openrouter.ai/api/v1"));
        let ep = Endpoint::from_vault("openrouter", &mut e, false).unwrap();
        let err = ep.auth_for("https://evil.example/v1/chat").unwrap_err();
        assert_eq!(err, "This key belongs to openrouter.ai");
        assert!(ep.auth_for("https://openrouter.ai.evil.example/x").is_err());
    }

    #[test]
    fn a_missing_key_or_url_says_what_to_do_and_still_clears_the_env() {
        let mut e = env(None, Some("https://x.test/v1"));
        let err = Endpoint::from_vault("openrouter", &mut e, false).unwrap_err();
        assert!(err.contains("notchling secret openrouter --"), "{err}");
        assert!(e.get("OPENROUTER_URL").is_none());
        let mut e = env(Some("k-1234"), None);
        let err = Endpoint::from_vault("openrouter", &mut e, false).unwrap_err();
        assert!(err.contains("has no URL"), "{err}");
        assert!(e.get("OPENROUTER_TOKEN").is_none());
    }

    #[test]
    fn plain_http_follows_the_policy() {
        let mut e = env(Some("sk-abc"), Some("http://gpu.tail1234.ts.net:8000/v1"));
        assert!(Endpoint::from_vault("openrouter", &mut e, false).is_err());
        let mut e = env(Some("sk-abc"), Some("http://gpu.tail1234.ts.net:8000/v1"));
        assert!(Endpoint::from_vault("openrouter", &mut e, true).is_ok());
        let mut e = env(Some("sk-abc"), Some("http://192.168.1.5:8000/v1"));
        assert!(Endpoint::from_vault("openrouter", &mut e, true).is_err());
        let mut e = env(Some("sk-abc"), Some("http://example.com/v1"));
        assert!(Endpoint::from_vault("openrouter", &mut e, true).is_err());
        assert!(Endpoint::keyless("http://127.0.0.1:11434/v1").is_ok());
        assert!(Endpoint::keyless("http://192.168.1.5:8000/v1").is_ok());
        assert!(Endpoint::keyless("http://example.com/v1").is_err());
        assert!(Endpoint::keyless("https://example.com/v1").is_ok());
    }

    #[test]
    fn a_saved_endpoint_follows_the_same_policy_without_the_flag() {
        let key = || Some(Secret::new("sk-abc".into()));
        assert!(Endpoint::saved("a", "https://api.example.com/v1/", key()).is_ok());
        assert!(Endpoint::saved("a", "http://localhost:11434/v1", key()).is_ok());
        assert!(Endpoint::saved("a", "http://gpu.tail1234.ts.net:8000/v1", key()).is_ok());
        assert!(Endpoint::saved("a", "http://192.168.1.5:8000/v1", key()).is_err());
        assert!(Endpoint::saved("a", "http://192.168.1.5:8000/v1", None).is_ok());
        assert!(Endpoint::saved("a", "http://example.com/v1", None).is_err());
        assert!(Endpoint::saved("a", "not a url", None).is_err());
        let ep = Endpoint::saved("a", "https://api.example.com/v1/", key()).unwrap();
        assert_eq!(ep.base, "https://api.example.com/v1");
        assert_eq!(ep.name, "a");
        assert_eq!(
            ep.auth_for("https://api.example.com/v1/models").unwrap()[0].1,
            "Bearer sk-abc"
        );
        assert!(ep.auth_for("https://evil.example/v1").is_err());
        assert!(format!("{ep:?}").contains("Secret(..)"));
        assert!(!format!("{ep:?}").contains("sk-abc"));
    }

    #[test]
    fn a_normalized_address_counts_a_vault_key_as_a_key() {
        assert_eq!(
            Endpoint::normalized("https://api.example.com/v1/", true).unwrap(),
            "https://api.example.com/v1"
        );
        assert!(Endpoint::normalized("http://192.168.1.5:8000/v1", false).is_ok());
        assert!(Endpoint::normalized("http://192.168.1.5:8000/v1", true).is_err());
    }

    #[test]
    fn the_host_is_the_urls_host_without_port_or_path() {
        let ep = Endpoint::keyless("http://127.0.0.1:8080/v1").unwrap();
        assert_eq!(ep.name, "local");
        assert_eq!(ep.host(), "127.0.0.1");
        let mut e = env(Some("sk-abc"), Some("https://openrouter.ai/api/v1/"));
        let ep = Endpoint::from_vault("openrouter", &mut e, false).unwrap();
        assert_eq!(ep.host(), "openrouter.ai");
    }

    #[test]
    fn hosts_are_told_apart() {
        assert_eq!(classify("127.0.0.1"), HostClass::Loopback);
        assert_eq!(classify("localhost"), HostClass::Loopback);
        assert_eq!(classify("100.100.1.2"), HostClass::Tailscale);
        assert_eq!(classify("100.200.1.2"), HostClass::Public);
        assert_eq!(classify("172.20.0.1"), HostClass::Private);
        assert_eq!(classify("10.0.0.1.evil.com"), HostClass::Public);
        assert_eq!(classify("x.tail1.ts.net"), HostClass::Tailscale);
    }

    #[test]
    fn a_keyless_endpoint_sends_no_authorization() {
        let ep = Endpoint::keyless("http://127.0.0.1:8000/v1").unwrap();
        assert!(ep
            .auth_for("http://127.0.0.1:8000/v1/models")
            .unwrap()
            .is_empty());
        assert!(ep.is_local());
    }
}
