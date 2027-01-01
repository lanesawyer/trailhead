use trailhead_model::{ParseError, Status, TaskKey};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A task in the way of a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    pub key: TaskKey,
    /// `None` for a task outside the caller's scope, whose status they can't see.
    pub status: Option<Status>,
}

fn blocked_by(blockers: &[Blocker]) -> String {
    let named: Vec<_> = blockers
        .iter()
        .map(|b| match b.status {
            Some(status) => format!("{} ({status})", b.key),
            None => b.key.to_string(),
        })
        .collect();
    let mut said = format!("blocked by {}", named.join(", "));
    if !blockers.is_empty() && blockers.iter().all(|b| b.status.is_some_and(Status::can_stack_on)) {
        said.push_str("; to build on work still in review, claim it stacked (`--stacked`, or `stacked: true`)");
    }
    said
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} not found")]
    NotFound(String),
    #[error("task is claimed by {holder}{}", expires_at.as_ref().map(|e| format!(" until {e}")).unwrap_or_default())]
    ClaimHeld { holder: String, holder_id: String, expires_at: Option<String> },
    #[error("you do not hold a claim on this task")]
    NotClaimHolder,
    #[error("your claim was lost ({0}); claim the task again before continuing")]
    ClaimLost(String),
    #[error("version conflict: expected {expected}, current is {current}")]
    VersionConflict { expected: i64, current: i64 },
    #[error("{}", blocked_by(.0))]
    BlockedBy(Vec<Blocker>),
    #[error("cannot move from {from} to {to}")]
    InvalidTransition { from: Status, to: Status },
    #[error("this needs human review before it can be approved or done")]
    ReviewRequired,
    #[error("dependency would create a cycle")]
    DependencyCycle,
    #[error("cannot undo: {entity} was changed later by event {later_event}")]
    UndoConflict { entity: String, later_event: i64 },
    #[error("cannot undo {0}: it is older than the 90-day undo window")]
    UndoWindowExpired(String),
    #[error("{0} already exists")]
    AlreadyExists(String),
    #[error("missing or invalid token")]
    Unauthorized,
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("this idempotency key was already used for a different request")]
    IdempotencyKeyReused,
    #[error("a request with this idempotency key is still in progress")]
    IdempotencyKeyInFlight,
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("rate limit exceeded; retry in {retry_after}s")]
    RateLimited { retry_after: u64 },
    #[error("database error: {0}")]
    Db(#[from] libsql::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("corrupt data: {0}")]
    Corrupt(String),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotFound(_) => "not_found",
            Error::ClaimHeld { .. } => "claim_held",
            Error::NotClaimHolder => "not_claim_holder",
            Error::ClaimLost(_) => "claim_lost",
            Error::VersionConflict { .. } => "version_conflict",
            Error::BlockedBy(_) => "blocked_by",
            Error::InvalidTransition { .. } => "invalid_transition",
            Error::ReviewRequired => "review_required",
            Error::DependencyCycle => "dependency_cycle",
            Error::UndoConflict { .. } => "undo_conflict",
            Error::UndoWindowExpired(_) => "undo_window_expired",
            Error::AlreadyExists(_) => "already_exists",
            Error::Unauthorized => "unauthorized",
            Error::Forbidden(_) => "forbidden",
            Error::IdempotencyKeyReused => "idempotency_key_reused",
            Error::IdempotencyKeyInFlight => "idempotency_key_in_flight",
            Error::Invalid(_) => "invalid",
            Error::RateLimited { .. } => "rate_limited",
            Error::Db(_) | Error::Json(_) | Error::Corrupt(_) => "internal",
        }
    }
}

impl From<ParseError> for Error {
    fn from(e: ParseError) -> Self {
        Error::Invalid(e.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(blockers: &[(&str, Option<Status>)]) -> String {
        let blockers = blockers.iter().map(|(key, status)| Blocker { key: (*key).into(), status: *status }).collect();
        Error::BlockedBy(blockers).to_string()
    }

    #[test]
    fn blocked_by_offers_a_stacked_claim_only_when_every_blocker_is_known_to_allow_one() {
        assert_eq!(
            said(&[("T-1", Some(Status::InReview)), ("T-2", Some(Status::Approved))]),
            "blocked by T-1 (in_review), T-2 (approved); to build on work still in review, claim it stacked \
             (`--stacked`, or `stacked: true`)"
        );
        assert_eq!(
            said(&[("T-1", Some(Status::InReview)), ("T-2", Some(Status::Open))]),
            "blocked by T-1 (in_review), T-2 (open)"
        );
        assert_eq!(
            said(&[("T-1", Some(Status::InReview)), ("(out of scope)", None)]),
            "blocked by T-1 (in_review), (out of scope)"
        );
    }
}
