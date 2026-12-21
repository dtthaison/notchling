use notchling_engine::forge::permission::Permission;

pub fn classify(method: &str, path: &str) -> Option<(String, Permission)> {
    if method == "GET" || method == "HEAD" {
        return None;
    }
    let rest = path.strip_prefix("/repos/")?;
    let mut parts = rest.splitn(3, '/');
    let owner = parts.next().filter(|p| !p.is_empty())?;
    let name = parts.next().filter(|p| !p.is_empty())?;
    let tail: Vec<&str> = parts
        .next()
        .unwrap_or_default()
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let permission = match (method, tail.as_slice()) {
        (_, ["issues", "comments", _]) | (_, ["issues", _, "comments"]) => Permission::Comment,
        ("POST", ["issues"])
        | (_, ["issues", _])
        | (_, ["issues", _, "labels" | "sub_issues"])
        | (_, ["issues", _, "labels", _]) => Permission::Issues,
        ("POST", ["pulls", _, "reviews" | "comments"]) => Permission::Comment,
        ("PUT", ["pulls", _, "merge"]) => Permission::Merge,
        ("POST", ["pulls"]) | ("PATCH", ["pulls", _]) => Permission::Pr,
        (_, ["git", "refs", ..]) | ("POST", ["git", "commits" | "trees" | "blobs"]) => {
            Permission::Push
        }
        ("PUT" | "DELETE", ["contents", ..]) => Permission::Push,
        ("POST", ["releases"]) | (_, ["releases", _]) => Permission::Release,
        _ => return None,
    };
    Some((format!("{owner}/{name}"), permission))
}
