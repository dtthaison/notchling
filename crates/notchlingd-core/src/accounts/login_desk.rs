use crate::accounts_login::{Check, LoginDesk, Place, SignInPage, SignedIn, Why};
use crate::accounts_ops::AccountsOps;
use crate::accounts_signin::OTHER_ACCOUNT;
use crate::limits_sources::ClaudeLimits;
use notchling_engine::limits::renew::Claim;
use notchling_locale::accounts as words;
use serde_json::Value;
use std::sync::{Arc, Weak};

pub type OpenPage = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub struct LiveDesk {
    pub limits: Arc<ClaudeLimits>,
    pub accounts: Weak<AccountsOps>,
    pub open: OpenPage,
}

pub(crate) fn how_it_ended(ended: &Value) -> SignedIn {
    let error = ended["error"].as_str().unwrap_or_default();
    match ended["state"].as_str() {
        Some("added") => SignedIn::Yes,
        Some("failed") if ended["reason"] == OTHER_ACCOUNT => {
            SignedIn::No(Why::other_account(error))
        }
        Some("failed") => SignedIn::No(Why::private(error)),
        _ => SignedIn::Cancelled,
    }
}

impl LoginDesk for LiveDesk {
    fn check(&self, place: &Place) -> Check {
        self.limits.read_login(&place.account, &place.seat())
    }

    fn changed(&self) {
        if let Some(accounts) = self.accounts.upgrade() {
            accounts.publish_changed();
        }
    }

    fn claim(&self, config_dir: Option<&str>) -> Option<Claim> {
        self.limits.claim(config_dir)
    }

    fn busy(&self, config_dir: Option<&str>) -> bool {
        self.limits.seat_busy(config_dir)
    }

    fn renew(&self, config_dir: Option<&str>) {
        self.limits.renew_seat(config_dir);
    }

    fn sign_in(&self, place: &Place) -> Result<SignInPage, Why> {
        let accounts = self
            .accounts
            .upgrade()
            .ok_or_else(|| Why::plain(words::login_stopped()))?;
        let (url, outcome) = accounts
            .sign_in_again(&place.account, place.seat())
            .map_err(|why| Why::plain(&why))?;
        Ok(SignInPage {
            url,
            wait: Box::new(move || how_it_ended(&outcome())),
        })
    }

    fn open(&self, url: &str) -> bool {
        (self.open)(url)
    }

    fn cancel(&self) {
        if let Some(accounts) = self.accounts.upgrade() {
            accounts.cancel_sign_in_again();
        }
    }
}

#[cfg(test)]
#[path = "login_desk_tests.rs"]
mod tests;
