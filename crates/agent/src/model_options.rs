use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
    Off,
}

impl Effort {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "off" => Ok(Self::Off),
            _ => Err("--effort takes low, medium, high or off"),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Off => "off",
        }
    }

    fn reasoning(self, minimum: &str) -> &str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Off => minimum,
        }
    }
}

#[derive(Clone, Copy)]
enum Reasoning {
    Effort(&'static str),
    Thinking,
    ThinkingWithSampling,
    EndpointDefault,
}

const REASONING: &[(&str, Reasoning)] = &[
    ("gpt-5.1", Reasoning::Effort("none")),
    ("gpt-5.2", Reasoning::Effort("none")),
    ("gpt-5.3", Reasoning::Effort("none")),
    ("gpt-5.4", Reasoning::Effort("none")),
    ("gpt-5.5", Reasoning::Effort("none")),
    ("gpt-5.6", Reasoning::Effort("none")),
    ("gpt-5", Reasoning::Effort("minimal")),
    ("gpt-6", Reasoning::Effort("none")),
    ("gpt-oss", Reasoning::Effort("low")),
    ("o1-preview", Reasoning::EndpointDefault),
    ("o1-mini", Reasoning::EndpointDefault),
    ("o1", Reasoning::Effort("low")),
    ("o3", Reasoning::Effort("low")),
    ("o4", Reasoning::Effort("low")),
    ("qwen3.5", Reasoning::ThinkingWithSampling),
    ("qwen3.6", Reasoning::Thinking),
    ("qwen3-coder", Reasoning::EndpointDefault),
    ("qwen3", Reasoning::Thinking),
    ("qwq", Reasoning::Thinking),
];

const VISION: &[&str] = &[
    "gpt-4o",
    "gpt-4.1",
    "gpt-5",
    "gpt-6",
    "o1",
    "o3",
    "o4",
    "qwen2-vl",
    "qwen2.5-vl",
    "qwen3-vl",
    "qwen3.5",
    "qwen3.6",
    "qwen4",
    "llava",
    "gemini-2",
    "gemini-3",
    "gemini-4",
];

fn model_name(id: &str) -> String {
    id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase()
}

fn in_family(model: &str, family: &str) -> bool {
    model
        .strip_prefix(family)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['-', '.', ':']))
}

pub fn supports_images(model: &str) -> bool {
    let model = model_name(model);
    !["o1-mini", "o1-preview", "o3-mini"]
        .iter()
        .any(|family| in_family(&model, family))
        && VISION.iter().any(|family| in_family(&model, family))
}

pub(crate) fn apply(model: &str, effort: Option<Effort>, body: &mut Value) {
    let model = model_name(model);
    let style = REASONING
        .iter()
        .find(|(family, _)| in_family(&model, family))
        .map_or(Reasoning::EndpointDefault, |(_, style)| *style);
    if let Some(effort) = effort {
        match style {
            Reasoning::Effort(minimum) => {
                body["reasoning_effort"] = json!(effort.reasoning(minimum))
            }
            Reasoning::Thinking | Reasoning::ThinkingWithSampling => {
                body["chat_template_kwargs"] = json!({"enable_thinking": effort != Effort::Off});
            }
            Reasoning::EndpointDefault => {}
        }
    }
    if matches!(style, Reasoning::ThinkingWithSampling) {
        let (temperature, top_p) = if effort == Some(Effort::Off) {
            (0.7, 0.8)
        } else {
            (0.6, 0.95)
        };
        if body.get("temperature").is_none() {
            body["temperature"] = json!(temperature);
        }
        body["top_p"] = json!(top_p);
        body["top_k"] = json!(20);
    }
}
