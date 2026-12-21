use notchling_locale as t;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub name: String,
    pub on: bool,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionsState {
    pub switches: Vec<Switch>,
    pub busy: bool,
    pub note: Option<String>,
    pub error: Option<String>,
}

pub fn parse(reply: &Value) -> Option<Vec<Switch>> {
    reply
        .get("permissions")?
        .as_array()?
        .iter()
        .map(|row| {
            Some(Switch {
                name: row.get("name")?.as_str()?.to_string(),
                on: row.get("on")?.as_bool()?,
                title: row.get("title")?.as_str()?.to_string(),
                detail: row.get("detail")?.as_str()?.to_string(),
            })
        })
        .collect()
}

pub fn state_line(switch: &Switch) -> String {
    if switch.on {
        t::settings::github_switch_on(&switch.title)
    } else {
        t::settings::github_switch_off(&switch.title)
    }
}

impl PermissionsState {
    pub fn find(&self, name: &str) -> Option<&Switch> {
        self.switches.iter().find(|s| s.name == name)
    }

    pub fn begin(&mut self, name: &str) -> Option<bool> {
        if self.busy {
            return None;
        }
        let on = self.find(name)?.on;
        self.busy = true;
        self.note = None;
        self.error = None;
        Some(on)
    }

    pub fn loaded(&mut self, reply: Result<Value, String>) {
        match reply {
            Ok(reply) => match parse(&reply) {
                Some(switches) => {
                    self.switches = switches;
                    self.error = None;
                }
                None => self.error = Some(t::settings::autonomy_not_read().to_string()),
            },
            Err(why) => self.error = Some(why),
        }
    }

    pub fn asked(&mut self, reply: Result<Value, String>) {
        self.busy = false;
        match reply {
            Ok(_) => self.note = Some(t::settings::github_switch_asked().to_string()),
            Err(why) => self.error = Some(why),
        }
    }

    pub fn turned_off(&mut self, reply: Result<Value, String>) {
        self.busy = false;
        if let Err(why) = reply {
            self.error = Some(why);
        }
    }
}
