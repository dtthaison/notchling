use super::HOST;

fn settings(organization: Option<&str>) -> String {
    match organization {
        Some(owner) => format!("https://{HOST}/organizations/{owner}/settings"),
        None => format!("https://{HOST}/settings"),
    }
}

pub fn new_app(organization: Option<&str>, state: &str) -> String {
    format!("{}/apps/new?state={state}", settings(organization))
}

pub fn installations(slug: &str) -> String {
    format!("https://{HOST}/apps/{slug}/installations/new")
}

pub fn permissions(organization: Option<&str>, slug: &str) -> String {
    format!("{}/apps/{slug}/permissions", settings(organization))
}
