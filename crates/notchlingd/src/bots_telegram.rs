use super::{Broker, BrokerError, Connector, Initiator, UseAsk, UseRule, THIS_MAC};
use notchling_engine::bots::channels::telegram::{self, Request, Telegram, ID};
use notchling_engine::bots::personal::secrets::SecretBook;
use notchling_engine::providers::{http_real::TlsHttp, HttpClient};
use notchling_engine::vault::redact::wipe_string;
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::sync::atomic::Ordering;

const CONNECTOR: Connector = Connector {
    id: ID,
    program: "",
    args: &[],
    package: "",
    secret_var: telegram::TOKEN_VAR,
    hosts: &["api.telegram.org"],
    private: true,
    read_only: false,
    tools: &[],
};

pub fn checked<'a>(book: &'a SecretBook, expected: &UseRule, now: i64) -> Option<&'a UseRule> {
    let rule = book
        .check(&UseAsk {
            entry: &expected.entry,
            organization: &expected.organization,
            bot: &expected.bot,
            connector: ID,
            tool: None,
            machine: THIS_MAC,
            initiator: Initiator::Event,
            tainted: false,
            now_ms: now,
        })
        .ok()?;
    (rule.id == expected.id && rule.telegram.is_some()).then_some(rule)
}

impl Broker {
    pub(crate) fn channel_ready(&self, rule: &UseRule) -> bool {
        self.source.available() && checked(&self.read_book(), rule, self.now_ms()).is_some()
    }

    pub(crate) fn channel_text(&self, rule: &UseRule, text: &str) -> String {
        let masked = self.masks_for(&rule.organization, &rule.bot).mask(text);
        if !masked.hits.is_empty() {
            self.tell_leaks(&rule.bot, ID, &masked.hits.into_iter().collect::<Vec<_>>());
        }
        masked.text
    }

    pub(crate) fn telegram(&self, rule: &UseRule, request: Request) -> Result<Value, BrokerError> {
        let stale = BrokerError::of("channel_unavailable");
        let poll = matches!(request, Request::Poll { .. });
        if !self.channel_ready(rule) {
            return Err(stale);
        }
        let live = self.start(&CONNECTOR, &rule.entry)?;
        let key = (
            rule.organization.clone(),
            rule.bot.clone(),
            format!("{ID}:{}", self.opened.fetch_add(1, Ordering::Relaxed)),
        );
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), live.clone());
        let result = (|| {
            let book = self.read_book();
            let current = checked(&book, rule, self.now_ms()).ok_or(stale.clone())?;
            let owner = current.telegram.as_ref().and_then(|s| s.owner);
            if !self.source.available()
                || (!poll
                    && (owner.is_none() || owner != rule.telegram.as_ref().and_then(|s| s.owner)))
            {
                return Err(stale.clone());
            }
            let mut chan = live.chan.lock().unwrap_or_else(|e| e.into_inner());
            self.request(
                &mut chan,
                "tools/call",
                json!({"owner":owner, "request":request}),
            )
        })();
        self.retire(&key, &live);
        let result = result?;
        if !self.channel_ready(rule) {
            return Err(stale);
        }
        let now = self.now_ms();
        if !poll {
            let _ = self.change_book(|book| book.record_use(&rule.id, now, None));
        }
        Ok(result)
    }
}

pub fn serve() {
    let Ok(token) = std::env::var(telegram::TOKEN_VAR) else {
        return;
    };
    if token.split_once(':').is_some_and(|(id, key)| {
        !id.is_empty()
            && id.bytes().all(|c| c.is_ascii_digit())
            && !key.is_empty()
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    }) {
        let _ = serve_io(
            &TlsHttp,
            &token,
            std::io::stdin().lock(),
            std::io::stdout().lock(),
        );
    }
    wipe_string(token);
}

fn serve_io(
    http: &dyn HttpClient,
    token: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> std::io::Result<()> {
    let max = (telegram::MAX_FILE * 4 / 3 + 16384) as u64;
    loop {
        let mut line = String::new();
        if input.by_ref().take(max).read_line(&mut line)? == 0 || !line.ends_with('\n') {
            return Ok(());
        }
        let mut msg: Value = serde_json::from_str(&line)?;
        let id = msg["id"].as_u64();
        let answer = match msg["method"].as_str() {
            Some("initialize") => json!({"id":id,"result":{}}),
            Some("notifications/initialized") => continue,
            Some("tools/call") => {
                let mut tg = Telegram {
                    http,
                    token,
                    owner: msg["params"]["owner"].as_i64(),
                    offset: 0,
                };
                let request: Request = serde_json::from_value(msg["params"]["request"].take())?;
                match tg.execute(request) {
                    Ok(result) => json!({"id":id,"result":result}),
                    Err(_) => json!({"id":id,"error":{"code":-32000}}),
                }
            }
            _ => return Ok(()),
        };
        writeln!(output, "{answer}")?;
        output.flush()?;
        if msg["method"] == "tools/call" {
            return Ok(());
        }
    }
}

#[cfg(test)]
#[path = "bots_telegram_tests.rs"]
mod tests;
