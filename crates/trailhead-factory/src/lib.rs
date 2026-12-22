//! The factory's domain types, the daemon contract and the five plugin seams
//! (`docs/factory/seams.md`). Vendor crates implement the traits; the control
//! plane and the in-sandbox daemon depend only on this crate.

pub mod clock;
pub mod codehost;
pub mod compute;
pub mod config;
pub mod daemon;
pub mod gateway;
pub mod grade;
pub mod harness;
pub mod host;
pub mod language;
pub mod logs;
pub mod messages;
pub mod money;
pub mod plan;
pub mod provider;
pub mod registry;
pub mod status;
pub mod target;
pub mod tracker;

use std::time::Duration;

pub use codehost::{
    BranchUpdate, Ci, CiState, CodeHost, Commit, FileChange, FileMode, MAX_LISTED_FILES, MergeOutcome, NewPr, OpenPr,
    PrRef, PrState, RateLimit, Repo,
};
pub use compute::{
    CheckpointId, Compute, Egress, IROH_DOMAINS, Labels, Program, Sandbox, SandboxFile, SandboxId, SandboxSpec, label,
};
pub use config::{
    Budget, CheckSpec, Checks, ComputeConfig, FactoryConfig, GATEWAY_ANTHROPIC_ID, GATEWAY_GIT_ID, GATEWAY_GITHUB_ID,
    GATEWAY_HOST, GATEWAY_PORT, Gate, GateKind, GradesConfig, MergeConfig, MergeMode, Profile, Role, TargetConfig,
    TargetSpec,
};
pub use daemon::{
    Check, CheckResult, Daemon, DaemonSecrets, DaemonVersion, FromDaemon, InstallHost, MISE_INSTALLER_HOSTS,
    MISE_VERSION_HOSTS, PrepareRequest, RunReport, RunRequest, RunResult, SPRITES_GATEWAY_LIST, Shots, ToDaemon,
    hosts_for, install_host_allowed,
};
pub use gateway::{
    AuthScheme, GatewayConnection, GatewayConnectionInfo, GatewayRequest, GatewayResponse, GatewaySandbox,
    GatewayState, Secret,
};
pub use grade::{ChangedFile, FileStatus, Grader, PrGrade, compile_glob, glob_match};
pub use harness::{
    EventSink, Feedback, FollowUp, Harness, RaiseGrade, RunContext, RunEvent, RunOutcome, ShotFiles, TaskSpec, Verdict,
    VerdictKind, conventional_title, is_conventional,
};
pub use host::HostConfig;
pub use language::{Language, languages};
pub use money::{Usage, Usd};
pub use plan::{
    NewPlanTask, PlanChanges, PlanContext, PlanFiles, PlanTask, PlanTaskUpdate, PlanTurn, Planning, ProposedGrade,
    ProposedTask, Spec, TASK_PLAN_KEY, TaskPlan,
};
pub use provider::{Endpoint, ModelAlias, ModelId, ModelProvider};
pub use registry::{HarnessKind, HarnessSecrets, HarnessSetup, ProviderKind, Registry};
pub use status::{
    ControlState, FactoryEvent, FactorySnapshot, FactoryState, RunPhase, RunStatus, SandboxState, SandboxStatus,
    Sequenced, TargetSpend, UsageWindow,
};
pub use target::{DEFAULT_TARGET, Spend, Target};
pub use tracker::{
    Answered, AttachmentRole, CI_REVIEWER, ChangesRequested, Credential, FollowUpTask, Grade, HISTORY_LIMIT,
    HumanContext, METADATA_KEY, MergeDecision, Merged, MergedBy, NOTICE_PAUSED, NOTICE_PLAN_DONE, NOTICE_REVIEW,
    Notice, NotificationAction, Patch, Picture, Priority, ProjectRepo, RequestKind, ReviewBreach, RunPatch, RunRecord,
    SOURCE_FACTORY, Said, Scope, SetAside, Status, Task, TaskKey, TaskNote, Tracker, WorkerBreach, in_ready_order,
    is_factory_agent, is_raised_by, key_number, raise_to_blocked_priority, raised_by,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, serde::Serialize, serde::Deserialize)]
pub enum Error {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("invalid config: {0}")]
    Config(String),
    /// The remote refused the request and repeating it won't change that (a 400 or 422, say), unlike
    /// [`Error::Other`] and [`Error::Unreachable`], which may be a blip worth retrying (see [`Error::is_transient`]).
    #[error("rejected: {0}")]
    Rejected(String),
    /// A resource the run needs is short right now (a full disk, say) and will be again only when something is
    /// freed. The work is worth retrying later, and waiting doesn't count as a failure of the task or the sandbox.
    #[error("unavailable: {0}")]
    Unavailable(String),
    /// The repo's `setup` check failed during a prepare. The checkout is otherwise ready (cloned, on its branch), so
    /// this points at the repo's code, not the sandbox: a rework can go on from it with the output as context.
    #[error("setup failed: {0}")]
    SetupFailed(String),
    /// The server couldn't be connected to at all (refused, no route), as opposed to a request that failed midway.
    /// Transient, like [`Error::Other`]: retry checks must treat the two alike (use [`Error::is_transient`]).
    #[error("unreachable: {0}")]
    Unreachable(String),
    /// The remote is turning requests away for now and says, or its rules do, how long to leave it. Transient, but only
    /// after `wait_secs`: asking sooner is refused too, and can lengthen the wait.
    #[error("rate limited: {message}")]
    RateLimited { message: String, wait_secs: u64 },
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Whether repeating the request might succeed: [`Error::Other`], [`Error::Unreachable`] and, once its wait is over
    /// ([`Error::wait`]), [`Error::RateLimited`]; not a refusal.
    pub fn is_transient(&self) -> bool {
        matches!(self, Error::Other(_) | Error::Unreachable(_) | Error::RateLimited { .. })
    }

    /// How long the remote wants to be left alone before the request is repeated, when it said.
    pub fn wait(&self) -> Option<Duration> {
        match self {
            Error::RateLimited { wait_secs, .. } => Some(Duration::from_secs(*wait_secs)),
            _ => None,
        }
    }

    /// [`Error::Rejected`] for a client error the remote won't answer differently next time (any 4xx but 408 and
    /// 429), otherwise [`Error::Other`].
    pub fn from_status(status: u16, msg: String) -> Error {
        if (400..500).contains(&status) && !matches!(status, 408 | 429) {
            Error::Rejected(msg)
        } else {
            Error::Other(msg)
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The deterministic name for a task's sandbox and sub-agent on one attempt
/// (`TRAIL-42`, attempt 1 → `trail-42-a1`), so the reconciler can match them
/// after a crash between creating one and recording it (`docs/factory/state.md`).
pub fn run_name(task: &TaskKey, attempt: u32) -> String {
    format!("{}-a{attempt}", task.0.to_ascii_lowercase())
}

/// The branch a task's work is published on (`TRAIL-42` → `factory/trail-42`). One spelling, because the control
/// plane names it and the gateway lets a worker write no other ref.
pub fn task_branch(task: &TaskKey) -> String {
    format!("factory/{}", task.0.to_ascii_lowercase())
}

/// The reviewer's sandbox and sub-agent for one review round of an attempt.
pub fn review_name(task: &TaskKey, attempt: u32, round: u32) -> String {
    format!("{}-r{round}", run_name(task, attempt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_and_other_are_transient() {
        assert!(Error::Unreachable("x".into()).is_transient());
        assert!(Error::Other("x".into()).is_transient());
        assert!(Error::RateLimited { message: "x".into(), wait_secs: 60 }.is_transient());
        assert!(!Error::Rejected("x".into()).is_transient());
        assert!(!Error::Forbidden("x".into()).is_transient());
    }

    #[test]
    fn from_status_rejects_only_client_errors_worth_not_repeating() {
        for status in [400, 404, 409, 422, 499] {
            assert!(matches!(Error::from_status(status, "x".into()), Error::Rejected(m) if m == "x"), "{status}");
        }
        for status in [200, 302, 399, 408, 429, 500, 503] {
            assert!(matches!(Error::from_status(status, "x".into()), Error::Other(m) if m == "x"), "{status}");
        }
    }

    #[test]
    fn run_names_are_deterministic() {
        let key = TaskKey("TRAIL-42".into());
        assert_eq!(run_name(&key, 1), "trail-42-a1");
        assert_eq!(review_name(&key, 2, 1), "trail-42-a2-r1");
        assert_eq!(task_branch(&key), "factory/trail-42");
    }
}
