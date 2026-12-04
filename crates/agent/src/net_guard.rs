use std::net::{IpAddr, SocketAddr};
use url::{Host, Url};

const BLOCKED_ADDRESS: &str = "WebFetch refused a local or private address.";

pub(crate) struct Target {
    url: Url,
}

impl Target {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        Self::new(Url::parse(text).map_err(|_| "WebFetch needs a valid URL.")?)
    }

    fn new(mut url: Url) -> Result<Self, String> {
        if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
            return Err("WebFetch needs an http or https URL.".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("WebFetch does not accept credentials in URLs.".into());
        }
        if let Some(name) = url
            .host_str()
            .and_then(|host| host.strip_suffix('.'))
            .map(str::to_owned)
        {
            url.set_host(Some(&name))
                .map_err(|_| "WebFetch needs a valid host.")?;
        }
        url.set_fragment(None);
        Ok(Self { url })
    }

    pub(crate) fn redirect(&self, location: &str) -> Result<Self, String> {
        Self::new(
            self.url
                .join(location)
                .map_err(|_| "WebFetch received an invalid redirect.")?,
        )
    }

    pub(crate) fn url(&self) -> &Url {
        &self.url
    }

    pub(crate) fn domain(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    fn ip(&self) -> Option<IpAddr> {
        match self.url.host()? {
            Host::Ipv4(ip) => Some(ip.into()),
            Host::Ipv6(ip) => Some(ip.into()),
            Host::Domain(_) => None,
        }
    }

    pub(crate) fn check_host(&self, allow_loopback: bool) -> Result<(), String> {
        if let Some(ip) = self.ip() {
            return check_ip(ip, allow_loopback);
        }
        let name = self.domain();
        if name.split('.').any(str::is_empty)
            || !name.contains('.')
            || [".localhost", ".local", ".internal", ".home.arpa"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            || name == "home.arpa"
        {
            return Err(BLOCKED_ADDRESS.into());
        }
        Ok(())
    }

    pub(crate) fn check_port(
        &self,
        allowed_by_rule: bool,
        allow_loopback: bool,
    ) -> Result<(), String> {
        let port = self.url.port_or_known_default();
        if port == Some(0)
            || (!matches!(port, Some(80 | 443))
                && !allowed_by_rule
                && !(allow_loopback && self.ip().is_some_and(|ip| ip.to_canonical().is_loopback())))
        {
            return Err("WebFetch needs an allow rule for ports other than 80 and 443.".into());
        }
        Ok(())
    }
}

pub(crate) fn check_addresses(addrs: &[SocketAddr], allow_loopback: bool) -> Result<(), String> {
    if addrs.is_empty() {
        return Err("WebFetch found no addresses for this host.".into());
    }
    addrs
        .iter()
        .try_for_each(|addr| check_ip(addr.ip(), allow_loopback))
}

fn check_ip(ip: IpAddr, allow_loopback: bool) -> Result<(), String> {
    let ip = ip.to_canonical();
    if allow_loopback && ip.is_loopback() {
        return Ok(());
    }
    let public = match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a != 0
                && a < 224
                && !ip.is_loopback()
                && !ip.is_private()
                && !ip.is_link_local()
                && !(a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a) && a != 0x2002 && (a != 0x2001 || b != 0)
        }
    };
    if public {
        Ok(())
    } else {
        Err(BLOCKED_ADDRESS.into())
    }
}

#[cfg(test)]
#[path = "net_guard_tests.rs"]
mod tests;
