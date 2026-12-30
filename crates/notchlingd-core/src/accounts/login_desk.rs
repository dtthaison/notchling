use crate::accounts_login::{Check, LoginDesk, SignInPage, SignedIn};
use crate::accounts_ops::AccountsOps;
use crate::limits_sources::ClaudeLimits;
use notchling_engine::limits::renew::LoginRenewer;
use notchling_locale::accounts as words;
use std::sync::{Arc, Weak};

pub type OpenPage = Arc<dyn Fn(&str) + Send + Sync>;

pub struct LiveDesk {
    pub limits: Arc<ClaudeLimits>,
    pub accounts: Weak<AccountsOps>,
    pub renewer: Arc<dyn LoginRenewer>,
    pub open: OpenPage,
}

impl LoginDesk for LiveDesk {
    fn check(&self, account: &str) -> Check {
        self.limits.read_login(account)
    }

    fn changed(&self) {
        if let Some(accounts) = self.accounts.upgrade() {
            accounts.publish_changed();
        }
    }

    fn busy(&self, config_dir: Option<&str>) -> bool {
        self.renewer.busy(config_dir)
    }

    fn renew(&self, config_dir: Option<&str>) {
        let _ = self.renewer.renew(config_dir);
    }

    fn sign_in(&self, account: &str) -> Result<SignInPage, String> {
        let accounts = self
            .accounts
            .upgrade()
            .ok_or_else(|| words::login_stopped().to_string())?;
        let (url, outcome) = accounts.sign_in_again(account)?;
        (self.open)(&url);
        let wait = Box::new(move || {
            let ended = outcome();
            match ended["state"].as_str() {
                Some("added") => SignedIn::Yes,
                Some("failed") => {
                    SignedIn::No(ended["error"].as_str().unwrap_or_default().to_string())
                }
                _ => SignedIn::Cancelled,
            }
        });
        Ok(SignInPage { url, wait })
    }
}

#[cfg(test)]
#[path = "login_desk_tests.rs"]
mod tests;
