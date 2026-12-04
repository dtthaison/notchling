const HIDDEN: &str = "***";
const WORDS: [&str; 5] = ["key", "token", "secret", "password", "passwd"];

fn credential_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    WORDS.iter().any(|w| name.contains(w))
}

fn userinfo(text: &str) -> String {
    let Some((scheme, rest)) = text.split_once("://") else {
        return text.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    match authority.rsplit_once('@') {
        Some((_, host)) => format!("{scheme}://{HIDDEN}@{host}{tail}"),
        None => text.to_string(),
    }
}

pub fn url(text: &str) -> String {
    let (head, fragment) = match text.split_once('#') {
        Some((head, fragment)) => (head, Some(fragment)),
        None => (text, None),
    };
    let (base, query) = match head.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (head, None),
    };
    let mut out = userinfo(base);
    if let Some(query) = query {
        out.push('?');
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, _)) if credential_name(key) => format!("{key}={HIDDEN}"),
                _ => pair.to_string(),
            })
            .collect();
        out.push_str(&pairs.join("&"));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

pub fn args(list: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut hide_next = false;
    for arg in list {
        if hide_next {
            out.push(HIDDEN.to_string());
            hide_next = false;
            continue;
        }
        if let Some(flag) = arg.strip_prefix("--") {
            match flag.split_once('=') {
                Some((name, _)) if credential_name(name) => {
                    out.push(format!("--{name}={HIDDEN}"));
                    continue;
                }
                None if credential_name(flag) => {
                    out.push(arg.clone());
                    hide_next = true;
                    continue;
                }
                _ => {}
            }
        }
        if arg.contains("://") {
            out.push(url(arg));
        } else {
            out.push(arg.clone());
        }
    }
    out
}

pub fn name_is_credential(name: &str) -> bool {
    credential_name(name)
}
