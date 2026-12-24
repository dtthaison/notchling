pub mod client;
pub mod serve;

use notchling_engine::providers::http_stream::Url;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "relay";

pub fn placeholder(var: &str) -> String {
    format!("{{{{vault:{var}}}}}")
}

pub fn origin(url: &str) -> Result<String, String> {
    let url = Url::parse(url.trim())?;
    let scheme = if url.https { "https" } else { "http" };
    let host = if url.host.contains(':') {
        format!("[{}]", url.host)
    } else {
        url.host.clone()
    };
    let default = if url.https { 443 } else { 80 };
    Ok(if url.port == default {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{}", url.port)
    })
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Asked {
    #[serde(rename = "i")]
    pub id: u64,
    #[serde(rename = "o", default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
    #[serde(
        rename = "c",
        default,
        with = "flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub cancel: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Open {
    #[serde(rename = "m")]
    pub method: String,
    #[serde(rename = "u")]
    pub url: String,
    #[serde(rename = "h")]
    pub headers: Vec<(String, String)>,
    #[serde(rename = "b", default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(rename = "c")]
    pub connect_ms: u64,
    #[serde(rename = "i")]
    pub idle_ms: u64,
    #[serde(rename = "d", default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Said {
    #[serde(
        rename = "r",
        with = "flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub ready: bool,
    #[serde(rename = "i", skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(rename = "s", skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(rename = "h", skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<(String, String)>>,
    #[serde(rename = "d", skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(rename = "b", skip_serializing_if = "Option::is_none")]
    pub bytes: Option<String>,
    #[serde(
        rename = "e",
        with = "flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub end: bool,
    #[serde(rename = "x", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(
        rename = "t",
        with = "flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub timeout: bool,
}

mod flag {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(set: &bool, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_u8(u8::from(*set))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
        Ok(u8::deserialize(from)? != 0)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
