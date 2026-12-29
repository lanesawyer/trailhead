//! Trailhead's domain core: schema, rules, claims, the ready queue and the event
//! log. Every interface (REST, MCP, CLI) goes through [`Store`].

mod apps;
mod attachments;
mod claims;
mod comments;
mod connectors;
mod db;
mod deps;
mod error;
mod events;
mod idempotency;
mod identity;
mod metadata;
mod notifications;
mod plan;
mod projects;
mod reminders;
mod set_aside;
mod store;
mod tasks;
mod tokens;
mod undo;
mod webhooks;
mod when;

pub use apps::{AppEventFilter, AppWrite, NewRecord, RecordChange, RecordPage};
pub use attachments::NewAttachment;
pub use claims::NamedClaim;
pub use comments::NewComment;
pub use deps::BlockersOf;
pub use error::{Blocker, Error, Result};
pub use events::{EventFilter, UNDO_WINDOW};
pub use idempotency::{StoredResponse, idempotency_fingerprint};
pub use notifications::{NewNotification, NotificationFilter};
pub use projects::{NewProject, ProjectPatch};
pub use reminders::{DEFAULT_REMINDER_WINDOW, DUE_SOON, OVERDUE};
pub use store::{Clock, Ctx, Store};
pub use tasks::{GradeFilter, NewTask, SearchFilter, TaskFilter, TaskPatch, TaskSort, parse_grade};
pub use tokens::{TokenOptions, TokenPatch};
pub use trailhead_model::*;
pub use webhooks::{MAX_FAILURES as WEBHOOK_MAX_FAILURES, webhook_signature};
pub use when::parse_at;
