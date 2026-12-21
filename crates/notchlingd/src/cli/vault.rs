use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("secrets", crate::vault_cli::secrets),
    run("secret", crate::vault_cli::secret),
    run("secret-request", |args| {
        crate::vault_cli::secret_request(args)
    }),
];
