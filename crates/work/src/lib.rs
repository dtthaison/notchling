#[allow(unused_imports)]
use notchling_engine::*;

pub mod bots;
pub mod checks;
pub mod delegate_ledger;
pub mod delivery;
pub mod github;
pub mod release;
#[cfg(test)]
mod store_host;
#[cfg(test)]
mod test_golden;
#[cfg(test)]
mod test_tmp;

pub fn crate_name() -> &'static str {
    "work"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        assert_eq!(crate_name(), "work");
    }
}
