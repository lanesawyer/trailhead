//! The local server: running it in the foreground, and managing it in the background.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde_json::json;

use super::print_json;
use crate::cli::ServerCmd;
use crate::client;
use crate::output::short_time;

pub(crate) async fn server(url: &str, cmd: &ServerCmd, json: bool) -> Result<()> {
    let (http, base) = client::http_and_base(url)?;
    let local = client::is_local(&base);
    if !local && !matches!(cmd, ServerCmd::Status) {
        bail!("{url} isn't a local server; only `trailhead server status` works against it");
    }
    let paths = trailhead_server::Paths::from_env().context("no home directory")?;
    let token = client::user_token(&paths);
    let health = || client::health(&http, &base, token.as_deref());
    match cmd {
        ServerCmd::Status => match health().await {
            Some(info) if json => {
                let unit = local_scope(&paths, local, &info);
                print_json(&status_json(serde_json::to_value(&info)?, unit.as_deref(), client::can_start_scoped()));
            }
            Some(info) => {
                let mut parts = vec!["running".to_string()];
                if let Some(pid) = info.pid {
                    parts.push(format!("pid {pid}"));
                }
                if let (Some(h), Some(p)) = (base.host_str(), base.port_or_known_default()) {
                    parts.push(format!("{h}:{p}"));
                }
                if let Some(v) = &info.version {
                    parts.push(format!("v{v}"));
                }
                if let Some(started) = info.started_at.as_deref().and_then(|s| s.parse::<jiff::Timestamp>().ok()) {
                    let up = jiff::Timestamp::now().duration_since(started);
                    let since = short_time(&started.to_string());
                    parts.push(format!("up {}h {}m (since {since})", up.as_hours(), up.as_mins() % 60));
                }
                println!("{}", parts.join(" · "));
                if info.ok == Some(false) {
                    println!("store can't serve requests: {}", info.store_error.as_deref().unwrap_or("unknown error"));
                }
                if let Some(exe) = &info.exe {
                    println!("binary {}", exe.display());
                }
                if let Some(db) = &info.db {
                    println!("db {}", db.display());
                }
                if let Some(unit) = local_scope(&paths, local, &info) {
                    println!("scope {unit}");
                    if client::is_shared_scope(&unit) {
                        println!("{}", shared_scope_warning(&unit, client::can_start_scoped()));
                    }
                }
                if let Some(runs) = info.runs_in_flight {
                    println!("factory runs in flight: {runs}");
                }
                if info.upgrade_pending == Some(true) {
                    println!(
                        "restarting onto the new binary once those finish (`trailhead server restart --now` cancels them)"
                    );
                } else if info.draining {
                    println!("draining: stops once those finish (`trailhead server stop --now` cancels them)");
                }
                if local && !client::is_ours(&paths, &info) {
                    println!("served from another data directory or machine (a tunnel?), not this CLI's");
                } else if local && client::is_stale(&info) && info.upgrade_pending != Some(true) {
                    println!("the binary has been rebuilt since; the next command restarts the server");
                }
            }
            None if json => print_json(&json!({ "ok": false })),
            None => println!("not running"),
        },
        ServerCmd::Start => match health().await {
            Some(info) if !client::is_ours(&paths, &info) => {
                bail!("a server from another data directory or machine (a tunnel?) is answering at {url}")
            }
            Some(_) => println!("already running"),
            None => {
                client::start_local_server(&http, &base).await?;
                println!("started");
            }
        },
        ServerCmd::Stop { now } => match client::stop_local(&http, &base, *now).await? {
            client::Stop::Stopped(pid) => println!("stopped (pid {pid})"),
            client::Stop::NotRunning => println!("not running"),
            client::Stop::Draining { pid, runs } => println!(
                "draining {runs} factory run(s) (pid {pid}); it stops when they finish. `trailhead server stop --now` cancels them"
            ),
        },
        ServerCmd::Restart { now } => {
            let runs = health().await.and_then(|h| h.runs_in_flight).unwrap_or(0);
            if runs > 0 && !now {
                bail!(
                    "{runs} factory run(s) in flight; `trailhead server restart --now` cancels them (they're requeued on the next start)"
                );
            }
            client::stop_local(&http, &base, true).await?;
            client::start_local_server(&http, &base).await?;
            let pid = health().await.and_then(|i| i.pid).map(|p| p.to_string()).unwrap_or_default();
            println!("restarted (pid {pid})");
        }
    }
    Ok(())
}

/// The warning for a server in a shared scope. A restart only helps when a scoped start would work from here;
/// otherwise `start_local_server` falls back to running unscoped and lands in the same scope again.
fn shared_scope_warning(unit: &str, can_scope: bool) -> String {
    let base =
        "warning: the server shares a scope with an app, terminal or login session; ending it would stop the server";
    if can_scope {
        format!("{base} (`trailhead server restart` starts it in its own)")
    } else if is_container_scope(unit) {
        format!(
            "{base}. This looks like a container, where there is no systemd user manager to give it its own scope and `loginctl enable-linger` doesn't apply. Run the server as the container's main process instead (`trailhead serve`), so the container's lifetime is the server's"
        )
    } else {
        format!(
            "{base}. `trailhead server restart` can't help: there is no reachable systemd user manager to give it its own scope (no user runtime dir, or `systemd-run --user` unavailable). On a login session, `loginctl enable-linger` keeps a user manager running"
        )
    }
}

/// Whether a cgroup scope belongs to a container runtime (`docker-<id>.scope`, `libpod-<id>.scope`, `crio-`,
/// `cri-containerd-`), which has no login session or user manager behind it.
fn is_container_scope(unit: &str) -> bool {
    ["docker-", "libpod-", "crio-", "cri-containerd-"].iter().any(|p| unit.starts_with(p))
}

/// The systemd unit the server runs in, when it is local, ours and this machine can say.
fn local_scope(paths: &trailhead_server::Paths, local: bool, info: &client::Health) -> Option<String> {
    if local && client::is_ours(paths, info) { info.pid.and_then(client::server_unit) } else { None }
}

/// The health document for `status --json`, plus `scope`, `shared_scope` and `can_scope` (whether `server restart`
/// could start the server in its own scope) when the scope is known.
fn status_json(mut health: serde_json::Value, unit: Option<&str>, can_scope: bool) -> serde_json::Value {
    if let (Some(unit), Some(obj)) = (unit, health.as_object_mut()) {
        obj.insert("scope".into(), json!(unit));
        obj.insert("shared_scope".into(), json!(client::is_shared_scope(unit)));
        obj.insert("can_scope".into(), json!(can_scope));
    }
    health
}

/// Replaces this process with the newly installed binary, same arguments, so the pid (and the scope the server runs
/// in) stays.
fn restart_onto_new_binary() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = client::current_exe()?;
    let err = std::process::Command::new(&exe).args(std::env::args_os().skip(1)).exec();
    bail!("restarting onto {}: {err}", exe.display())
}

/// Runs the server in this process until stopped. `factory_on_terminal` also prints the factory's log lines, which
/// otherwise only go to `factory.log` (`trailhead factory run`).
#[cfg_attr(not(feature = "factory"), expect(unused_variables))]
pub(crate) async fn serve(bind: &str, factory_on_terminal: bool, foreground: bool) -> Result<()> {
    let paths = trailhead_server::Paths::from_env().context("no home directory")?;
    #[cfg(feature = "factory")]
    trailhead_factory_server::init_server_logging(&paths, "info,tower_http=warn", factory_on_terminal);
    #[cfg(not(feature = "factory"))]
    trailhead_log::init_stdout(trailhead_log::env_filter_or("info,tower_http=warn"));
    let cfg = trailhead_server::LocalConfig {
        bind: bind.parse().with_context(|| format!("bad bind address {bind}"))?,
        db: std::env::var_os("TRAILHEAD_DB").map(PathBuf::from).unwrap_or_else(|| paths.db()),
        creds: paths.creds(),
        user_name: std::env::var("USER").unwrap_or_else(|_| "me".into()),
        pid_file: Some(paths.pid_file()),
        lock_file: Some(paths.lock_file()),
        foreground,
        instance: Some(paths.instance_or_create()?),
        factory: Some(paths.clone()),
        shell: Some(paths.clone()),
    };
    match trailhead_server::serve_local(cfg).await.map_err(anyhow::Error::from_boxed)? {
        trailhead_server::Exit::Stopped => Ok(()),
        trailhead_server::Exit::Restart => restart_onto_new_binary(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_scope_warning_suggests_restart_only_when_it_can_scope() {
        assert!(shared_scope_warning("session-3.scope", true).contains("`trailhead server restart` starts it"));
        let w = shared_scope_warning("session-3.scope", false);
        assert!(!w.contains("starts it in its own"));
        assert!(w.contains("loginctl enable-linger"));
    }

    #[test]
    fn shared_scope_warning_points_containers_at_the_main_process() {
        let w = shared_scope_warning("docker-0123abcd.scope", false);
        assert!(w.contains("container's main process"));
        assert!(!w.contains("keeps a user manager running"));
        assert!(is_container_scope("libpod-ab12.scope"));
        assert!(!is_container_scope("session-3.scope"));
    }

    #[test]
    fn status_json_adds_scope_and_shared_scope_flag() {
        let v = status_json(json!({ "pid": 1 }), Some("app-gnome-code-1.scope"), true);
        assert_eq!(v["can_scope"], true);
        assert_eq!(v["scope"], "app-gnome-code-1.scope");
        assert_eq!(v["shared_scope"], true);
        let v = status_json(json!({ "pid": 1 }), Some("vte-spawn-0a1b.scope"), false);
        assert_eq!(v["can_scope"], false);
        assert_eq!(v["shared_scope"], true);
        let v = status_json(json!({ "pid": 1 }), Some("trailhead-server-1.scope"), true);
        assert_eq!(v["shared_scope"], false);
        assert_eq!(status_json(json!({ "pid": 1 }), None, true), json!({ "pid": 1 }));
    }
}
