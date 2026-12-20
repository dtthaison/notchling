pub const SHARED_PROVIDERS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "ymail.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "zoho.com",
    "yandex.com",
    "yandex.ru",
    "qq.com",
    "163.com",
    "126.com",
    "fastmail.com",
    "hey.com",
    "tutanota.com",
];
const SECOND_LEVEL: &[&str] = &[
    "co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go",
];

pub fn shared_provider(domain: &str) -> bool {
    let d = domain.trim().trim_end_matches('.').to_lowercase();
    SHARED_PROVIDERS.iter().any(|p| d == *p)
}

pub fn registrable(domain: &str) -> bool {
    let d = domain.trim().to_lowercase();
    let labels: Vec<&str> = d.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if labels.len() < 2 || !labels.iter().all(label_ok) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let second = labels[labels.len() - 2];
    !(tld.len() == 2 && SECOND_LEVEL.contains(&second) && labels.len() < 3)
}

pub fn suggest_pattern(target: &str) -> String {
    let t = target.trim();
    match t.rsplit_once('@') {
        Some((_, domain)) if registrable(domain) && !shared_provider(domain) => {
            format!("*@{}", domain.to_lowercase())
        }
        _ => t.to_string(),
    }
}
