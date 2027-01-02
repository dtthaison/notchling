use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ends {
    Before(usize),
    After(usize),
}

pub(super) struct Wire {
    pub(super) write: Arc<FakeWrite>,
    pub(super) remote: std::path::PathBuf,
    pub(super) sent: Mutex<Vec<&'static str>>,
    pub(super) ends: Mutex<Option<Ends>>,
    pub(super) pushed: Mutex<Option<Hook>>,
}

impl Wire {
    fn end_if(&self, now: Ends) {
        let due = {
            let mut ends = self.ends.lock().unwrap();
            let due = *ends == Some(now);
            if due {
                *ends = None;
            }
            due
        };
        assert!(!due, "the daemon ended {now:?}");
    }
}

impl WriteTransport for Wire {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&serde_json::Value>,
        bearer: &str,
    ) -> Result<notchling_work::github::write::WriteResponse, notchling_work::github::Error> {
        let n = {
            let mut sent = self.sent.lock().unwrap();
            sent.push(method);
            sent.len()
        };
        self.end_if(Ends::Before(n));
        if let Some(sha) = branch_at(&self.remote) {
            if let Some(hook) = self.pushed.lock().unwrap().take() {
                hook();
            }
            for pull in self.write.pulls() {
                self.write
                    .set_pull_head(pull["number"].as_u64().unwrap(), &sha);
            }
        }
        let answer = self.write.send(method, path, body, bearer);
        self.end_if(Ends::After(n));
        answer
    }
}

pub(super) fn branch_at(remote: &Path) -> Option<String> {
    let out = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .arg("--git-dir")
        .arg(remote)
        .args([
            "rev-parse",
            "--verify",
            "-q",
            &format!("refs/heads/{BRANCH}"),
        ])
        .output()
        .unwrap();
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

impl Flow {
    pub(super) fn boot(&self) {
        let root = std::fs::canonicalize(self.dir.path()).unwrap();
        let data = root.join("data");
        let trees = Arc::new(BotWorktrees::new(&data));
        let transport: Arc<dyn WriteTransport> = self.wire.clone();
        let clock = self.clock.clone();
        let publish = RealPublish::new(
            self.store.clone(),
            AppClient::new(transport),
            Arc::new(FakeKeys),
            [
                SwitchFlag::in_memory("bots", "Bots are off.", true),
                self.vault.clone(),
            ],
            root.join("publish"),
            Arc::new(move || clock.now_ms()),
        )
        .with_remote(format!("file://{}", self.wire.remote.display()));
        let parts = parts(BuildEdges {
            store: self.store.clone(),
            outputs: Arc::new(OutputStore::new(&data)),
            github: self.github.clone(),
            publish: Arc::new(publish),
            checks: self.machine.clone(),
            commits: Arc::new(RealCommits {
                trees: trees.clone(),
                store: self.store.clone(),
            }),
            trees,
            session: self.model.clone(),
            fences: Arc::new(FenceDir::new(&data)),
            delegate: self.delegate.clone(),
            limits: Arc::new(Usable),
            usage: Arc::new(NoUsage),
            notices: self.notices.clone(),
            clock: self.clock.clone(),
            hook_command: "hook".to_string(),
            clones: data.join("bots/clones"),
            timing: BuildTiming {
                ci_poll: std::time::Duration::from_millis(1),
                ci_limit: std::time::Duration::from_secs(5),
            },
        });
        *self.recipes.lock().unwrap() = with_builders(Recipes::new(), &parts);
    }
}
