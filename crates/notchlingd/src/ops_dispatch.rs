use super::*;

impl Ops {
    pub(super) fn dispatch(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        if let Some(bridge) = self.bridge.as_ref().filter(|b| b.spec(op).is_some()) {
            let reply = bridge.call(op, args)?;
            return Ok(crate::bridge_reads::shown(caller.tier, op, reply));
        }
        if let Some(codex) = self.codex.as_ref().filter(|c| c.spec(op).is_some()) {
            if op == ops::CODEX_SEND
                && args.get("job").is_some_and(|j| !j.is_null())
                && caller.client != ClientKind::Node
            {
                return Err(ApiError::bad_request(
                    "job is set by the cluster, not by a caller",
                ));
            }
            if matches!(op, ops::CODEX_STOP | ops::CODEX_SEND) {
                let by = crate::control_stops::current_stopper(Some(caller));
                return crate::control_stops::with_stopper(by, || codex.call(op, args));
            }
            return codex.call(op, args);
        }
        if let Some(agy) = self.agy.as_ref().filter(|a| a.spec(op).is_some()) {
            if matches!(op, ops::AGY_CANCEL | ops::AGY_SEND) {
                let by = crate::control_stops::current_stopper(Some(caller));
                return crate::control_stops::with_stopper(by, || agy.call(op, args));
            }
            return agy.call(op, args);
        }
        if let Some(pages) = self.pages.as_ref().filter(|p| p.spec(op).is_some()) {
            if caller.tier != Tier::App {
                return crate::search_scope::call(self.reads.as_deref(), pages, caller, op, args);
            }
            return pages.call(op, args);
        }
        if let Some(group) = self.group(op) {
            return group.call(caller, op, args);
        }
        match (op, &self.acting) {
            (ops::SESSIONS_LIST, _) => self.sessions_list(caller, args).map(|(list, _)| list),
            (ops::PROMPTS_LIST, Some(acting)) => {
                let local = acting.call(caller, op, args)?;
                Ok(match &self.prompts {
                    Some(prompts) => prompts.merge(local, caller),
                    None => local,
                })
            }
            (op, Some(acting)) => acting.call(caller, op, args),
            (op, None) => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn other_rows(&self, delegated: bool) -> Vec<Value> {
        let Some(other) = &self.every else {
            return Vec::new();
        };
        other.values_with_delegated(crate::acting_ops::now_ms(), delegated)
    }

    fn keep_own_accounts(&self, caller: &Caller, list: &mut Value) {
        let organization = crate::reads_ops::verified_org(caller);
        let mine = self.codex.as_ref().zip(organization);
        let mine = mine.map(|(codex, organization)| codex.accounts_in(&organization));
        crate::codex_ops::keep_accounts(list, &mine.unwrap_or_default());
    }

    pub(super) fn sessions_list(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<(Value, bool), ApiError> {
        let (mut list, landed) = self.every_row(caller, args)?;
        if caller.tier != Tier::App {
            self.keep_own_accounts(caller, &mut list);
        }
        Ok((list, landed))
    }

    fn every_row(&self, caller: &Caller, args: &Value) -> Result<(Value, bool), ApiError> {
        let tools = asked_tools(args)?;
        let delegated = with_delegated(args)?;
        let (shell, codex) = with_remote_kinds(args)?;
        if tools == Tools::Others {
            return Ok((Value::Array(self.other_rows(delegated)), true));
        }
        let every = tools == Tools::All;
        let landed = self.first.wait(self.first_wait);
        let list = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let list = if every {
            let mut rows = tagged(list, CLAUDE);
            rows.extend(self.other_rows(delegated));
            if let Some(shells) = &self.shells {
                rows.extend(shells.rows());
            }
            Value::Array(rows)
        } else {
            list
        };
        let list = crate::sessions_args::mark_folders_gone(list);
        match &self.remote {
            Some(remote) if caller.client != ClientKind::Node && every => {
                Ok((remote.merge_all(&list), landed))
            }
            Some(remote) if caller.client != ClientKind::Node && (shell || codex) => {
                Ok((remote.merge_kinds(&list, shell, codex), landed))
            }
            Some(remote) if caller.client != ClientKind::Node => Ok((remote.merge(&list), landed)),
            _ => Ok((list, landed)),
        }
    }
}
