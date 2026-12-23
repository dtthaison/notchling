use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("vaultReminderSent", K::Dict, D::Empty, false, "Vault expiry reminders already sent: secret to days")
        .never("Vault reminders sent", "Expiry reminders the vault already sent", "the vault's own record"),
];
