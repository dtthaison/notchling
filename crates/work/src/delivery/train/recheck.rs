use super::types::{Eject, Member, Refusal, Standing};

fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn refuse(member: &Member, reason: String, approval: bool) -> Refusal {
    Refusal {
        eject: Eject {
            number: member.number,
            head: member.head.clone(),
            reason,
        },
        approval,
    }
}

fn judge_one(member: &Member, seen: Option<&Standing>) -> Option<Refusal> {
    let Some(seen) = seen.filter(|s| s.open) else {
        return Some(refuse(
            member,
            "it was closed or is gone before it could land".to_string(),
            false,
        ));
    };
    if seen.head != member.head {
        return Some(refuse(
            member,
            format!(
                "its head moved from {} to {} after the batch was tested",
                short(&member.head),
                short(&seen.head)
            ),
            false,
        ));
    }
    if seen.changes_requested {
        return Some(refuse(
            member,
            "changes were requested before it could land".to_string(),
            true,
        ));
    }
    if !seen.approved_at_head {
        return Some(refuse(
            member,
            "its approval is gone before it could land".to_string(),
            true,
        ));
    }
    if seen.mergeable == Some(false) {
        return Some(refuse(
            member,
            "it no longer merges cleanly before it could land".to_string(),
            false,
        ));
    }
    None
}

pub fn judge(members: &[Member], seen: &[Standing]) -> Vec<Refusal> {
    members
        .iter()
        .filter_map(|m| judge_one(m, seen.iter().find(|s| s.number == m.number)))
        .collect()
}
