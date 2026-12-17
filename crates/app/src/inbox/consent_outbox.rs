use notchling_locale as t;
use serde_json::Value;

use super::consent_card::text;

pub(super) fn outbox_line(line: &str, args: &Value) -> Option<String> {
    Some(match line {
        "consent-outbox-message" => {
            t::consent::outbox_message(text(args, "name")?, text(args, "text")?)
        }
        "consent-outbox-edit" => t::consent::outbox_edit(text(args, "old")?, text(args, "new")?),
        "consent-outbox-remove" => t::consent::outbox_remove().to_owned(),
        "consent-outbox-hold" => t::consent::outbox_hold().to_owned(),
        "consent-outbox-release" => t::consent::outbox_release().to_owned(),
        "consent-outbox-resend" => t::consent::outbox_resend().to_owned(),
        "consent-outbox-discard" => t::consent::outbox_discard(
            text(args, "count")?,
            text(args, "name")?,
            text(args, "text")?,
        ),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "consent_outbox_tests.rs"]
mod tests;
