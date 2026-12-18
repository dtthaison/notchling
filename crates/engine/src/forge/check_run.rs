#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conclusion {
    Success,
    Failure,
    Neutral,
}

impl Conclusion {
    pub fn as_str(&self) -> &'static str {
        match self {
            Conclusion::Success => "success",
            Conclusion::Failure => "failure",
            Conclusion::Neutral => "neutral",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRun {
    pub name: String,
    pub head_sha: String,
    pub conclusion: Conclusion,
    pub title: String,
    pub summary: String,
    pub details_url: String,
}

impl CheckRun {
    pub fn api_words(&self, slug: &str) -> Vec<String> {
        let mut words = vec![
            "api".to_string(),
            "-X".to_string(),
            "POST".to_string(),
            format!("repos/{slug}/check-runs"),
            "-f".to_string(),
            format!("name={}", self.name),
            "-f".to_string(),
            format!("head_sha={}", self.head_sha),
            "-f".to_string(),
            "status=completed".to_string(),
            "-f".to_string(),
            format!("conclusion={}", self.conclusion.as_str()),
            "-f".to_string(),
            format!("output[title]={}", self.title),
            "-f".to_string(),
            format!("output[summary]={}", self.summary),
        ];
        if self.details_url.starts_with("https://") {
            words.push("-f".to_string());
            words.push(format!("details_url={}", self.details_url));
        }
        words
    }
}
