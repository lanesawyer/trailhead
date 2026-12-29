//! The command line: every command, flag and its help text.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use trailhead_core::CommentKind;

/// Trailhead: a headless task engine for humans and agents.
#[derive(Parser)]
#[command(version, about, after_help = IDENTITY_HELP)]
pub(crate) struct Cli {
    /// Print full JSON instead of terse lines.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// The server [default: `url` in <config dir>/config.toml, which `login` sets, else http://127.0.0.1:7241].
    #[arg(long, global = true, env = "TRAILHEAD_URL")]
    pub(crate) url: Option<String>,
    #[arg(long, global = true, env = "TRAILHEAD_TOKEN", hide_env_values = true)]
    pub(crate) token: Option<String>,
    /// Act as a local agent, using its saved token [env: TRAILHEAD_AGENT].
    #[arg(long = "as", global = true, value_name = "AGENT")]
    pub(crate) agent: Option<String>,
    /// Act as yourself, ignoring TRAILHEAD_AGENT and the agent in .trailhead.toml.
    #[arg(long, global = true, conflicts_with = "agent")]
    pub(crate) as_me: bool,
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

const IDENTITY_HELP: &str = "\
Identity, first match wins:
  1. --token / TRAILHEAD_TOKEN
  2. --as <agent> / TRAILHEAD_AGENT
  3. agent = \"...\" in the nearest .trailhead.toml at or above the working directory
  4. your own saved credential
--as-me skips 2 and 3. A .trailhead.toml may also set project = \"KEY\" as the default -p.

Saved tokens live in the OS keyring when one is available, else in 0600 files in the
config directory. TRAILHEAD_NO_KEYRING=1 skips the keyring.";

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// Open, unclaimed, unblocked tasks in priority order.
    Ready {
        #[arg(short, long, env = "TRAILHEAD_PROJECT")]
        project: Option<String>,
        /// Only tasks with this grade: 1 to 4, graded or ungraded.
        #[arg(long)]
        grade: Option<String>,
        #[arg(short = 'n', long)]
        limit: Option<i64>,
    },
    /// List tasks. Defaults to everything not done or cancelled.
    Ls {
        #[arg(short, long, env = "TRAILHEAD_PROJECT")]
        project: Option<String>,
        /// Comma-separated statuses.
        #[arg(short, long)]
        status: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        /// Include done and cancelled.
        #[arg(short, long)]
        all: bool,
        /// Only tasks scheduled for today or earlier: today's plan.
        #[arg(long)]
        today: bool,
        /// Only tasks with this grade: 1 to 4, graded or ungraded.
        #[arg(long)]
        grade: Option<String>,
        /// Only tasks with exactly this title, ignoring case and surrounding space.
        #[arg(long)]
        title: Option<String>,
        #[arg(short = 'n', long)]
        limit: Option<i64>,
    },
    /// Show a task with its claim, dependencies and comments.
    Show {
        task: String,
    },
    /// Create a task.
    Add(AddArgs),
    /// Change a task's fields.
    Edit(EditArgs),
    /// Take a lease on a task and start it. Prints the last handoff.
    Claim {
        task: String,
        /// Lease length in seconds.
        #[arg(long)]
        ttl: Option<i64>,
        /// Claim a blocked task to build on work still in review, as with the next PR of a stack. Every unfinished
        /// blocker must be in_review or approved. Not for a blocker that is a decision someone has yet to make.
        #[arg(long)]
        stacked: bool,
    },
    /// Claims you hold and when they expire.
    Mine,
    /// Extend your lease.
    Renew {
        task: String,
        #[arg(long)]
        ttl: Option<i64>,
    },
    /// Give a task back.
    Release {
        task: String,
    },
    /// Set a task aside, as a person: its open questions are answered with a note saying so, its grade is cleared and
    /// it goes back to open, so the factory leaves it until it is graded again.
    #[command(name = "set-aside")]
    SetAside {
        task: String,
        /// Why, kept on the note's second line.
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Mark done, optionally leaving a handoff first.
    Done {
        task: String,
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Send for human review.
    Review {
        task: String,
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Approve work in review: cleared to finish. Humans and a project's reviewers.
    Approve {
        task: String,
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Cancel a task, optionally recording that it duplicates another.
    Cancel {
        task: String,
        /// The task this one duplicates. Shown by `show` on both.
        #[arg(long)]
        duplicate_of: Option<String>,
    },
    Reopen {
        task: String,
    },
    /// Delete a task (undoable).
    Rm {
        task: String,
    },
    /// Comment on a task.
    Comment {
        task: String,
        body: String,
        /// handoff, progress, question, decision or note.
        #[arg(short, long, default_value = "note")]
        kind: CommentKind,
        /// User or agent id to address.
        #[arg(long)]
        to: Option<String>,
    },
    /// Attach a picture (a PNG of at most 2 MiB) to a task.
    Attach {
        task: String,
        file: std::path::PathBuf,
        /// A short label, such as ticklist-today-dark. Defaults to the file's name without its extension.
        #[arg(long)]
        name: Option<String>,
        /// before or after.
        #[arg(long)]
        role: Option<trailhead_core::AttachmentRole>,
        /// Groups pictures taken together, such as a run id or a commit.
        #[arg(long)]
        set: Option<String>,
    },
    /// List a task's pictures.
    Attachments {
        task: String,
    },
    /// What you've been told: the unread notifications, newest first.
    Inbox {
        /// Also those read or resolved.
        #[arg(long)]
        all: bool,
        /// At most this many.
        #[arg(long, default_value_t = 50)]
        limit: i64,
        /// Mark this one read, by id.
        #[arg(long, value_name = "ID", conflicts_with = "read_all")]
        read: Option<uuid::Uuid>,
        /// Mark every one read.
        #[arg(long)]
        read_all: bool,
    },
    /// Record a review verdict on a task: approve or request-changes. Doesn't move the task.
    Verdict {
        task: String,
        #[arg(value_parser = ["approve", "request-changes"])]
        verdict: String,
        body: String,
        /// The model that reviewed, if an agent.
        #[arg(long)]
        model: Option<String>,
    },
    /// Leave a handoff: what's done, what's left, gotchas.
    Handoff {
        task: String,
        body: String,
    },
    /// Ask a question; parks the task until answered.
    Ask {
        task: String,
        body: String,
        #[arg(long)]
        to: Option<String>,
    },
    /// Resolve a question, optionally answering it. Takes the task key (when it
    /// has one open question) or the question's comment id.
    Answer {
        #[arg(value_name = "TASK_OR_COMMENT_ID")]
        comment_id: String,
        body: Option<String>,
    },
    /// BLOCKER must finish before BLOCKED.
    Block {
        blocker: String,
        blocked: String,
    },
    Unblock {
        blocker: String,
        blocked: String,
    },
    /// Full-text search over tasks and comments.
    Search {
        query: Vec<String>,
        #[arg(short = 'n', long)]
        limit: Option<i64>,
    },
    /// The event log, newest first.
    Log {
        task: Option<String>,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: i64,
    },
    /// Follow events live as they happen.
    Watch {
        /// Only this task's events.
        task: Option<String>,
        /// Comma-separated kind prefixes, e.g. `task.,comment.`.
        #[arg(short, long)]
        kinds: Option<String>,
        /// Replay from after this event id instead of starting now.
        #[arg(long)]
        after: Option<i64>,
    },
    /// Undo an event or batch. With no arguments, undoes your last batch.
    Undo {
        event_id: Option<i64>,
        #[arg(long)]
        batch: Option<String>,
    },
    /// Revert everything an agent did since a time.
    Revert {
        actor_id: String,
        /// RFC 3339 timestamp or YYYY-MM-DD.
        #[arg(long)]
        since: String,
    },
    #[command(subcommand)]
    Project(ProjectCmd),
    #[command(subcommand)]
    Agent(AgentCmd),
    #[command(subcommand)]
    Token(TokenCmd),
    /// Outbound webhooks (humans only; in an agent repo, add --as-me).
    #[command(subcommand)]
    Webhook(WebhookCmd),
    Whoami,
    /// Save a token for the server at --url, read from stdin. Get one on the server's
    /// machine with `trailhead agent add <name> --print-token`.
    Login,
    /// Speak MCP over stdin/stdout, forwarding to the server's /mcp endpoint.
    /// For MCP clients that launch a command, e.g. `trailhead --as claude mcp`.
    Mcp,
    /// The software factory. The server runs its control plane when the user config.toml lists `[factory] repos`;
    /// these inspect it, set it up, and turn it off and on.
    #[cfg(feature = "factory")]
    #[command(subcommand)]
    Factory(FactoryCmd),
    /// The software factory, which this build leaves out.
    #[cfg(not(feature = "factory"))]
    #[command(disable_help_flag = true)]
    Factory {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// The connectors the server runs from the apps repo: list them, turn one on or off, change its settings, run
    /// it now, and give it its secrets. Acts as you, whatever `--as` or `.trailhead.toml` says: only a person may.
    #[command(subcommand)]
    Connector(ConnectorCmd),
    /// Start the Trailhead window: the newest shell the server built from the apps repo named by `[shell] repo` in
    /// the user config.toml, falling back to the one before when it fails to start. Arguments after it go to the
    /// shell.
    #[command(args_conflicts_with_subcommands = true)]
    App {
        #[command(subcommand)]
        cmd: Option<AppCmd>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// Manage the local background server.
    #[command(subcommand)]
    Server(ServerCmd),
    /// Run the server in the foreground.
    Serve {
        #[arg(long, env = "TRAILHEAD_BIND", default_value = trailhead_server::DEFAULT_BIND)]
        bind: String,
        /// Set by the CLI when it starts the server in the background.
        #[arg(long, hide = true)]
        background: bool,
    },
}

#[derive(Args)]
pub(crate) struct AddArgs {
    pub(crate) title: String,
    #[arg(short, long, env = "TRAILHEAD_PROJECT")]
    pub(crate) project: Option<String>,
    #[arg(short, long)]
    pub(crate) description: Option<String>,
    /// 1 (urgent) to 4 (low).
    #[arg(short = 'P', long)]
    pub(crate) priority: Option<i64>,
    /// Risk grade, 1 to 4. Only a human can create a task with one.
    #[arg(long)]
    pub(crate) grade: Option<String>,
    #[arg(long)]
    pub(crate) parent: Option<String>,
    /// The deadline: a day (YYYY-MM-DD, today, tomorrow, fri), optionally with a time
    /// (fri 5pm), a time alone for today, or an RFC 3339 timestamp.
    #[arg(long, num_args = 1..=3)]
    pub(crate) due: Option<Vec<String>>,
    /// When to work on it: a day (YYYY-MM-DD, today, tomorrow, fri), optionally with a
    /// time (today 1pm, 2026-10-20 13:30), or a time alone for today.
    #[arg(long, num_args = 1..=3)]
    pub(crate) on: Option<Vec<String>>,
    /// Tasks that must finish first.
    #[arg(long, value_delimiter = ',')]
    pub(crate) after: Vec<String>,
    /// Tasks this one blocks.
    #[arg(long, value_delimiter = ',')]
    pub(crate) blocks: Vec<String>,
}

#[derive(Args)]
pub(crate) struct EditArgs {
    pub(crate) task: String,
    #[arg(long)]
    pub(crate) title: Option<String>,
    #[arg(short, long)]
    pub(crate) description: Option<String>,
    #[arg(short = 'P', long)]
    pub(crate) priority: Option<i64>,
    /// Risk grade, 1 to 4, or "none" to clear it. Agents can only raise an existing grade.
    #[arg(long)]
    pub(crate) grade: Option<String>,
    /// The deadline, as for `add --due`, or "none".
    #[arg(long, num_args = 1..=3)]
    pub(crate) due: Option<Vec<String>>,
    /// When to work on it, as for `add --on`, or "none".
    #[arg(long, num_args = 1..=3)]
    pub(crate) on: Option<Vec<String>>,
    #[arg(short, long)]
    pub(crate) status: Option<String>,
    /// Move it under this task (e.g. the factory's queue), or "none" to make it top-level.
    #[arg(long)]
    pub(crate) parent: Option<String>,
    /// Set a metadata key, `a.b=value` (JSON, else a string; a string `factory.*` field like `factory.sandbox`
    /// keeps the raw text even if it parses as JSON, except `null`); `a.b=null` removes it. Repeatable.
    #[arg(long, value_name = "KEY=VALUE")]
    pub(crate) meta: Vec<String>,
    /// Fail if the task changed since this version.
    #[arg(long)]
    pub(crate) version: Option<i64>,
}

#[derive(Subcommand)]
pub(crate) enum ProjectCmd {
    Ls {
        #[arg(short, long)]
        all: bool,
    },
    Add {
        key: String,
        name: String,
        #[arg(long)]
        brief: Option<String>,
        #[arg(long)]
        brief_file: Option<PathBuf>,
        /// Agents must send work for review.
        #[arg(long)]
        review: bool,
    },
    Show {
        project: String,
    },
    Edit {
        project: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        brief: Option<String>,
        #[arg(long)]
        brief_file: Option<PathBuf>,
        #[arg(long)]
        review: Option<bool>,
        /// Comma-separated agents that may approve review work here; "" clears it.
        #[arg(long, value_delimiter = ',')]
        reviewers: Option<Vec<String>>,
        #[arg(long)]
        archive: bool,
        #[arg(long)]
        unarchive: bool,
        /// The repo (`owner/name`) whose factory works this project's graded tasks. Humans only.
        #[arg(long, value_name = "OWNER/NAME")]
        factory_repo: Option<String>,
        /// The directory in that repo the project's changes stay inside; without it, the whole repo.
        #[arg(long, value_name = "PATH", requires = "factory_repo")]
        factory_path: Option<String>,
        /// Stop the project pointing at a repo, so no factory works it.
        #[arg(long, conflicts_with = "factory_repo")]
        no_factory: bool,
    },
}

#[cfg(feature = "factory")]
#[derive(Subcommand)]
pub(crate) enum FactoryCmd {
    /// Run the server in the foreground with the factory's log on the terminal too, to watch it; Ctrl-C drains the
    /// factory's runs and stops, a second Ctrl-C cancels them. The background server runs the factory by itself.
    Run {
        #[arg(long, env = "TRAILHEAD_BIND", default_value = trailhead_server::DEFAULT_BIND)]
        bind: String,
    },
    #[command(flatten)]
    Control(Box<trailhead_factory_server::Command>),
    /// Turn the server's control plane back on. Needs no server; takes effect when the server restarts.
    Enable,
    /// Turn the server's control plane off, even when a broken factory configuration keeps the server from starting.
    /// Needs no server; takes effect when the server restarts.
    Disable,
}

#[derive(Subcommand)]
pub(crate) enum ConnectorCmd {
    /// Every connector the apps repo's last build holds: on or off, its last run, and what it still needs.
    Ls,
    /// One connector: its settings, secrets (set or not, never their values), feeds and the apps they fill, and runs.
    Show { id: String },
    /// Turn it on, so the server runs it every `every` once it has what it needs. Makes its agent, `connector/<id>`.
    Enable { id: String },
    /// Turn it off. A run in progress finishes.
    Disable { id: String },
    /// Change one of its settings: a list takes each word given (`set github repos a/b c/d`), a boolean true or false,
    /// an integer its digits (`set jira since -- -5` for a negative one), a string the words joined.
    Set {
        id: String,
        setting: String,
        #[arg(required_unless_present = "unset", conflicts_with = "unset")]
        value: Vec<String>,
        /// Clear the setting instead.
        #[arg(long)]
        unset: bool,
    },
    /// Run it now; returns once the run has started.
    Run { id: String },
    /// Save its secrets on the server's machine, read from stdin (no echo at a terminal): each one it declares, or
    /// only the one named. Kept in the credential store the factory's secrets are in; the API never shows them.
    Login { id: String, secret: Option<String> },
    /// Remove its saved secrets, or only the one named.
    Logout { id: String, secret: Option<String> },
}

#[derive(Subcommand)]
pub(crate) enum AppCmd {
    /// What the server's builder has built: the current and previous builds, one building, the last failure.
    Status,
    /// On a machine with no apps repo of its own (a laptop): build and run the window from the builds of the server
    /// at this iroh endpoint id, which `trailhead factory check` prints there as `endpoint`. Saved
    /// as `[shell] from` in the user config; `trailhead app` then builds each of that server's builds here and
    /// restarts onto them. Needs cargo on this machine, and no Trailhead server.
    #[cfg(feature = "factory")]
    From { endpoint: String },
    /// Install the window as an app of the desktop's, with its icon, so it starts from the dock: on a Mac,
    /// `~/Applications/Trailhead.app`, which runs `trailhead app` with this terminal's PATH; on Linux, a desktop entry
    /// and icons under `~/.local/share` whose `Exec` runs `trailhead app` by this CLI's path. Run it again after the
    /// CLI moves.
    Install,
}

#[derive(Subcommand)]
pub(crate) enum ServerCmd {
    /// Is it running, on which binary, and since when.
    Status,
    /// Start it in the background if it isn't running.
    Start,
    /// Stop it gracefully. With factory runs in flight it drains: no new runs, and it stops when those finish.
    Stop {
        /// Cancel the factory's runs in flight instead of waiting; they're requeued on the next start.
        #[arg(long)]
        now: bool,
    },
    /// Stop it and start it again, e.g. after a rebuild. Refuses while factory runs are in flight, unless `--now`.
    Restart {
        /// Cancel the factory's runs in flight; they're requeued on the next start.
        #[arg(long)]
        now: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum AgentCmd {
    Ls,
    /// Create an agent. Run as an agent, this creates a sub-agent named
    /// `<agent>/<name>` that can never have more access than its parent.
    Add {
        name: String,
        /// Limit the token to these projects (comma-separated keys).
        #[arg(long, value_delimiter = ',')]
        projects: Vec<String>,
        /// Let the token reach these apps' data (comma-separated ids). Without, it reaches none.
        #[arg(long, value_delimiter = ',')]
        apps: Vec<String>,
        /// Requests per minute the token may make.
        #[arg(long)]
        rate_limit: Option<i64>,
        /// Print only the token instead of saving it, to hand to another machine's `trailhead login`.
        #[arg(long)]
        print_token: bool,
    },
    /// Revoke an agent and every sub-agent under it.
    Revoke {
        name: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum WebhookCmd {
    Ls,
    /// Send events to URL, signed with a secret shown once.
    Add {
        /// Where to POST events. (Not `url`: that's the global server flag.)
        #[arg(value_name = "URL")]
        target: String,
        /// Comma-separated event kind prefixes, e.g. `task.,comment.created`. Default: everything.
        #[arg(short, long, value_delimiter = ',')]
        kinds: Vec<String>,
    },
    Rm {
        id: String,
    },
    /// Recent delivery attempts.
    Log {
        id: String,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: i64,
    },
}

#[derive(Subcommand)]
pub(crate) enum TokenCmd {
    Ls,
    /// Issue a token for yourself (or --agent) and print it once, e.g. for
    /// `trailhead login` on another machine. Humans only.
    Add {
        /// What the token is for, e.g. the machine it goes to.
        name: String,
        /// Issue it for this agent of yours instead.
        // Its own id: `agent` is the global `--as`'s, and sharing it made this flag act as that agent.
        #[arg(long = "agent", id = "token_agent")]
        agent: Option<String>,
        /// Limit the token to these projects (comma-separated keys).
        #[arg(long, value_delimiter = ',')]
        projects: Vec<String>,
        /// Let it reach these apps' data (comma-separated ids). Without, an agent's token reaches none and yours
        /// what you do.
        #[arg(long, value_delimiter = ',')]
        apps: Vec<String>,
        /// Requests per minute the token may make.
        #[arg(long)]
        rate_limit: Option<i64>,
        /// How long it works for, e.g. 30m, 12h, 7d. Default: until revoked.
        #[arg(long, value_parser = parse_lifetime)]
        expires: Option<i64>,
    },
    Revoke {
        id: String,
    },
    /// Change a token's limits without reissuing it.
    Edit {
        id: String,
        /// Comma-separated project keys; "all" opens it to every project.
        #[arg(long, value_delimiter = ',')]
        projects: Option<Vec<String>>,
        /// Comma-separated app ids; "default" goes back to the token's default: none for an agent's, every app for
        /// yours.
        #[arg(long, value_delimiter = ',')]
        apps: Option<Vec<String>>,
        /// Requests per minute, or "none" to remove the limit.
        #[arg(long)]
        rate_limit: Option<String>,
    },
}

/// A lifetime like `90s`, `30m`, `12h` or `7d`, in seconds.
pub(crate) fn parse_lifetime(s: &str) -> Result<i64, String> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (n, unit) = s.split_at(split);
    let n: i64 = n.parse().map_err(|_| format!("expected a number then s, m, h or d, like 30m: {s:?}"))?;
    let per = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(format!("expected s, m, h or d after the number, like 30m: {s:?}")),
    };
    match n.checked_mul(per) {
        Some(secs) if secs > 0 => Ok(secs),
        _ => Err(format!("lifetime must be positive and sane: {s:?}")),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use clap::CommandFactory;

    use super::{Cli, Cmd, WebhookCmd, parse_lifetime};

    #[test]
    fn meta_help_mentions_the_string_field_exception() {
        let mut cmd = Cli::command();
        let edit = cmd.find_subcommand_mut("edit").expect("edit subcommand");
        let help = edit.render_long_help().to_string();
        assert!(help.contains("string `factory.*` field"), "{help}");
    }

    #[test]
    fn webhook_url_does_not_clobber_the_server_url() {
        let cli = Cli::try_parse_from(["trailhead", "--url", "http://127.0.0.1:1", "webhook", "add", "http://hook/x"])
            .unwrap();
        assert_eq!(cli.url.as_deref(), Some("http://127.0.0.1:1"));
        assert!(matches!(cli.cmd, Cmd::Webhook(WebhookCmd::Add { ref target, .. }) if target == "http://hook/x"));
    }

    #[test]
    fn connector_commands_parse() {
        use super::ConnectorCmd;
        let parse = |args: &[&str]| match Cli::try_parse_from([&["trailhead", "connector"], args].concat()) {
            Ok(Cli { cmd: Cmd::Connector(c), .. }) => Ok(c),
            Ok(_) => panic!("not a connector command"),
            Err(e) => Err(e),
        };
        let set = parse(&["set", "github", "repos", "a/b", "c/d"]).unwrap();
        assert!(matches!(set, ConnectorCmd::Set { ref value, unset: false, .. } if value == &["a/b", "c/d"]));
        assert!(matches!(
            parse(&["set", "github", "repos", "--unset"]).unwrap(),
            ConnectorCmd::Set { unset: true, .. }
        ));
        assert!(parse(&["set", "github", "repos"]).is_err(), "a value or --unset");
        assert!(parse(&["set", "github", "repos", "x", "--unset"]).is_err());
        let negative = parse(&["set", "jira", "since", "--", "-5"]).unwrap();
        assert!(matches!(negative, ConnectorCmd::Set { ref value, .. } if value == &["-5"]));
        assert!(matches!(parse(&["login", "github"]).unwrap(), ConnectorCmd::Login { secret: None, .. }));
        assert!(matches!(parse(&["logout", "github", "token"]).unwrap(), ConnectorCmd::Logout { secret: Some(_), .. }));
        for args in
            [&["ls"][..], &["show", "github"], &["enable", "github"], &["disable", "github"], &["run", "github"]]
        {
            parse(args).unwrap();
        }
        assert!(Cli::try_parse_from(["trailhead", "--json", "connector", "ls"]).unwrap().json);
    }

    #[test]
    fn lifetimes() {
        assert_eq!(parse_lifetime("30m"), Ok(1800));
        assert_eq!(parse_lifetime("7d"), Ok(604_800));
        assert!(parse_lifetime("0h").is_err());
        assert!(parse_lifetime("5").is_err());
        assert!(parse_lifetime("h").is_err());
    }
}
