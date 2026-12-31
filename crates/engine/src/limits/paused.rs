use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PausedWhy {
    LoginExpired,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paused {
    pub reason: PausedWhy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other_account: bool,
}

impl Paused {
    pub fn login_expired(fetched: Option<f64>) -> Paused {
        Paused {
            reason: PausedWhy::LoginExpired,
            fetched,
            other_account: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_reads_and_writes_the_wire_form() {
        let paused = Paused::login_expired(Some(1_800_000_000.0));
        let value = serde_json::to_value(paused).unwrap();
        assert_eq!(
            value,
            json!({"reason": "login_expired", "fetched": 1_800_000_000.0})
        );
        assert_eq!(serde_json::from_value::<Paused>(value).unwrap(), paused);
        let never = serde_json::to_value(Paused::login_expired(None)).unwrap();
        assert_eq!(never, json!({"reason": "login_expired"}));
    }
}
