use std::process::Command;

use crate::remembered::{ChoiceItem, Found};
use crate::remembered_access::{account_home, SecurityItem};

const READ_FLAG: &str = "--probe-switch-choices-read";
const SERVICE: &str = "Notchling Switch Choices Probe";
const ACCOUNT: &str = "probe";
const DATA: &[u8] = b"[\"probe\"]";

fn item() -> Option<SecurityItem> {
    Some(SecurityItem::new(&account_home()?, SERVICE, ACCOUNT))
}

pub fn kind(partition: Option<&str>) -> &'static str {
    match partition.and_then(|p| p.split_once(':')).map(|p| p.0) {
        Some("teamid") => "teamid",
        Some("cdhash") => "cdhash",
        Some("apple") => "apple",
        Some("apple-tool") => "apple-tool",
        _ => "other",
    }
}

pub fn read() -> i32 {
    let Some(item) = item() else {
        eprintln!("probe: this account has no home folder");
        return 1;
    };
    match item.verdict() {
        Ok(Some(verdict)) => {
            let kinds: Vec<&str> = verdict
                .partitions
                .iter()
                .map(|p| kind(p.as_deref()))
                .collect();
            println!("partitions: {}", kinds.join(", "));
            match verdict.refused {
                None => println!("access list: accepted"),
                Some(why) => println!("access list: refused ({why:?})"),
            }
        }
        Ok(None) => println!("access list: no item"),
        Err(e) => println!("access list: unreadable ({e})"),
    }
    let accepted = matches!(item.read(), Ok(Found::Data(data)) if data == DATA);
    println!(
        "second read: {}",
        if accepted { "accepted" } else { "refused" }
    );
    i32::from(!accepted)
}

pub fn run() -> i32 {
    let (Some(item), Ok(exe)) = (item(), std::env::current_exe()) else {
        eprintln!("probe: this account's home or this program can't be found");
        return 1;
    };
    if let Err(e) = item.delete().and_then(|()| item.write(DATA)) {
        eprintln!("probe: the item couldn't be made ({e})");
        return 1;
    }
    println!("made: {SERVICE}");
    let read = Command::new(exe).arg(READ_FLAG).status();
    let deleted = item.delete();
    match &deleted {
        Ok(()) => println!("deleted: {SERVICE}"),
        Err(e) => eprintln!("probe: the item couldn't be deleted ({e})"),
    }
    let accepted = read.is_ok_and(|status| status.success());
    i32::from(!accepted || deleted.is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_kind_of_a_partition_is_printed() {
        assert_eq!(kind(Some("teamid:SECRET")), "teamid");
        assert_eq!(kind(Some("cdhash:ab")), "cdhash");
        assert_eq!(kind(Some("SECRET")), "other");
        assert_eq!(kind(None), "other");
    }

    #[test]
    fn the_probe_never_names_the_real_item() {
        assert_ne!(SERVICE, crate::remembered::SERVICE);
        assert_ne!(ACCOUNT, crate::remembered::ACCOUNT);
    }
}
