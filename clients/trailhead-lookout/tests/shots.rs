//! Lookout drawn to PNGs, named `lookout-<view>-<theme>`: its main views, each set up from fixtures, and a task's
//! pictures in the inspector and the large view (`pictures`), from PNGs drawn in memory. `#[ignore]`d,
//! since it needs a render adapter: `mise run shots` runs every app's, and says where the pictures went.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, MenuAction, MenuEvent};
use serde_json::{Value, json};
use trailhead_factory::logs::{LogLevel, LogLine};
use trailhead_factory::{
    ControlState, FactorySnapshot, RunPhase, RunStatus, SandboxState, SandboxStatus, TaskKey, Usd,
};
use trailhead_lookout::LOOKOUT;
use trailhead_lookout::Lookout;
use trailhead_lookout::board::View;
use trailhead_lookout::factory::{FactoryItem, FactoryUpdate};
use trailhead_lookout::graph::OpenGraph;
use trailhead_lookout::graph::edit::{NodeAct, NodeEdit};
use trailhead_lookout::inspector::{OpenComposer, Selection, Subject};
use trailhead_lookout::logs::{LogItem, LogUpdate};
use trailhead_lookout::peak::orbit::Orbit;
use trailhead_lookout::peak::projects::{FilterMenu, ProjectChoices, Shown};
use trailhead_lookout::peak::resort::{FLAG_SECS, RIDE_SECS, Rides, resort_at};
use trailhead_lookout::peak::{Camps, Framing, HikerHover, HikerOf, MapMode, MilestoneOf, PointedAt};
use trailhead_lookout::pictures::{OpenFolds, PictureBytes, WantsPicture};
use trailhead_lookout::settings::{FACTORY_SETTINGS, LOGS_SETTINGS};
use trailhead_shell::connection::{Api, Connection};
use trailhead_shell::fixture;
use trailhead_shell::fixture::{
    agent_json, at, claim_json, comment_json, project_json, sid, sync_event, task_json, user_json,
};
use trailhead_shell::mirror::Mirrored;
use trailhead_shell::net::ApiAccess;
use trailhead_shell::settings::{OpenSettings, PageId, SettingsModal};
use trailhead_shell::sync::Snapshot;
use trailhead_shell::testing::shot::{ShotApp, ShotOptions, ShotTheme, shot};
use trailhead_shell::testing::{feed, fill, set_connection, settle};
use trailhead_shell::{ActiveApp, ShellPlugin};
use trailhead_ui::{ButtonGroup, ModalRoot, TextSize};
use trailhead_wire::ui::RepoSnapshot;

/// Saves the view as it is now, and fails on a frame with nothing drawn in it.
fn save(shot: &mut ShotApp, view: &str) {
    let picture = shot.picture();
    let name = shot.options().name("lookout", view);
    assert_eq!(picture.size(), shot.options().pixels(), "{name} is the size asked for");
    assert!(picture.colors() > 16, "{name} has only {} colors: nothing was drawn", picture.colors());
    println!("{}", picture.save(&name).display());
}

fn task(id: &str, key: &str, title: &str, status: &str, priority: i64) -> Value {
    task_json(json!({"id": id, "key": key, "title": title, "status": status, "priority": priority}))
}

/// Two projects, and tasks in every status: subtasks, a grade, holders, a question, a handoff, a blocker and a PR.
fn snapshot() -> Snapshot {
    let repo = |r: &str| json!({"factory": {"repo": r}});
    let projects = vec![
        project_json(json!({"id": "p1", "key": "TRAIL", "name": "Trailhead", "metadata": repo("o/trailhead")})),
        project_json(json!({"id": "p2", "key": "OPS", "name": "Operations"})),
        project_json(json!({"id": "p3", "key": "BDE", "name": "Bevy Data Explorer", "metadata": repo("o/bde")})),
        project_json(json!({"id": "p4", "key": "HYF", "name": "Haunt Your Friends", "metadata": repo("o/hyf")})),
        project_json(json!({"id": "p5", "key": "SHOP", "name": "Shopping"})),
    ];
    let mut tasks = vec![
        task("t1", "TRAIL-1", "Draw every view to a PNG with no window", "open", 1),
        task("t2", "TRAIL-2", "Software rendering in the sandbox image", "in_progress", 2),
        task("t3", "TRAIL-3", "Attach before and after to the pull request", "in_review", 2),
        task("t4", "TRAIL-4", "Show the pictures on the task", "open", 2),
        task("t5", "TRAIL-5", "Name each view the same way in every app", "done", 3),
        task("t6", "TRAIL-6", "A shots test for the example app", "approved", 3),
        task("t7", "TRAIL-7", "A shots test for Lookout", "in_progress", 2),
        task("t8", "OPS-1", "Rotate the deploy keys", "needs_input", 4),
    ];
    tasks[1]["grade"] = json!(2);
    tasks[2]["grade"] = json!(3);
    tasks[2]["metadata"] = json!({"factory": {"attempt": 1, "sandbox": "trail-3-a1",
        "pr": {"repo": {"owner": "o", "name": "r"}, "number": 9, "url": "https://host/o/r/pull/9"}}});
    tasks[3]["blocked_by"] = json!([sid("t3")]);
    tasks[5]["parent_id"] = json!(sid("t1"));
    tasks[6]["parent_id"] = json!(sid("t1"));
    tasks[7]["project_id"] = json!(sid("p2"));
    tasks[7]["metadata"] = json!({"factory": {"attempt": 1, "sandbox": "ops-1-a1"}});
    tasks[1]["claim"] = claim_json(json!({"task_id": "t2", "holder_id": "u1"}));
    tasks[2]["claim"] = claim_json(json!({"task_id": "t3", "holder_id": "a1"}));
    tasks[6]["claim"] = claim_json(json!({"task_id": "t7", "holder_id": "a2"}));
    tasks[7]["open_questions"] = json!([comment_json(json!({"id": "c1", "task_id": "t8", "kind": "question",
        "author_id": "a2", "body": "Which keys rotate first?", "created_at": at(1)}))]);
    tasks[2]["last_handoff"] = comment_json(json!({"id": "c2", "task_id": "t3", "kind": "handoff",
        "author_id": "a1", "body": "Attached both, side by side.", "created_at": at(2)}));
    let agents = vec![
        agent_json(json!({"id": "a1", "name": "factory/trail-3-a1"})),
        agent_json(json!({"id": "a2", "name": "claude"})),
    ];
    let users = vec![user_json(json!({"id": "u1", "name": "lane"}))];
    Snapshot { at: 1, projects, agents, users, tasks, ..Default::default() }
}

/// The factory's pool: TRAIL-3's run in its sandbox, one sandbox paused and two idle.
fn factory() -> FactoryItem {
    let sandbox = |name: &str, state, task: Option<&str>, role: Option<&str>| SandboxStatus {
        name: name.into(),
        target: None,
        state,
        task: task.map(|t| TaskKey(t.into())),
        role: role.map(Into::into),
        warm: true,
        own: false,
    };
    let run = RunStatus {
        task: TaskKey("TRAIL-3".into()),
        phase: RunPhase::Checks,
        sandbox: Some("trail-3-a1".into()),
        steps: 42,
        tool_calls: 57,
        spend: Usd(1_870_000),
        last_tool: Some("Bash".into()),
        started: 0,
        phase_started: 0,
    };
    let snapshot = FactorySnapshot {
        control: ControlState::Up,
        last_error: None,
        sandboxes: vec![
            sandbox("trail-3-a1", SandboxState::Busy, Some("TRAIL-3"), Some("worker")),
            sandbox("ops-1-a1", SandboxState::Paused, Some("OPS-1"), Some("worker")),
            sandbox("pool-1", SandboxState::Idle, None, None),
            sandbox("pool-2", SandboxState::Idle, None, None),
        ],
        runs: vec![run],
        seq: 1,
        holding: None,
        restart_for: Vec::new(),
        targets: Vec::new(),
        human_grades: None,
        queue: Vec::new(),
        usage: Vec::new(),
    };
    FactoryItem(FactoryUpdate::Snapshot(vec![RepoSnapshot { repo: "o/r".into(), snapshot }]))
}

/// Runs in every phase, so the hikers stand at five heights on TRAIL's peak, a run on each of two other projects'
/// peaks, TRAIL-3 at the gate waiting on a person's review (its run over), and OPS-1 parked on a question; each run in a sandbox, on Sprites or on Docker, with
/// a few idle, one paused for OPS-1 and one broken, so both basecamps show every kind of tent.
fn climbing() -> FactoryItem {
    climbing_with(RunPhase::Reviewing)
}

/// [`climbing`], with TRAIL-6's run in `trail_6`: back at the agent after its review asked for changes, say.
fn climbing_with(trail_6: RunPhase) -> FactoryItem {
    let run = |task: &str, phase, sandbox: &str| RunStatus {
        task: TaskKey(task.into()),
        phase,
        sandbox: Some(sandbox.into()),
        steps: 12,
        tool_calls: 20,
        spend: Usd(640_000),
        last_tool: Some("Edit".into()),
        started: 0,
        phase_started: 0,
    };
    let sandbox = |name: &str, target: &str, state, task: Option<&str>| SandboxStatus {
        name: name.into(),
        target: Some(target.into()),
        state,
        task: task.map(|t| TaskKey(t.into())),
        role: task.map(|_| "worker".into()),
        warm: true,
        own: false,
    };
    let snapshot = |runs, sandboxes| FactorySnapshot {
        control: ControlState::Up,
        last_error: None,
        sandboxes,
        runs,
        seq: 2,
        holding: None,
        restart_for: Vec::new(),
        targets: Vec::new(),
        human_grades: None,
        queue: Vec::new(),
        usage: Vec::new(),
    };
    let busy = |name, target, task| sandbox(name, target, SandboxState::Busy, Some(task));
    let mut trail = snapshot(
        vec![
            run("TRAIL-2", RunPhase::Preparing { cold: false }, "trail-2-a1"),
            run("TRAIL-7", RunPhase::Agent, "trail-7-a1"),
            run("TRAIL-4", RunPhase::Checks, "trail-4-a1"),
            run("TRAIL-1", RunPhase::Checks, "trail-1-a1"),
            run("TRAIL-6", trail_6, "trail-6-a1"),
        ],
        vec![
            busy("trail-2-a1", "sprites", "TRAIL-2"),
            busy("trail-7-a1", "sprites", "TRAIL-7"),
            sandbox("trail-3-a1", "sprites", SandboxState::Idle, None),
            busy("trail-4-a1", "sprites", "TRAIL-4"),
            busy("trail-1-a1", "sprites", "TRAIL-1"),
            busy("trail-6-a1", "sprites", "TRAIL-6"),
            sandbox("pool-1", "sprites", SandboxState::Idle, None),
            sandbox("pool-2", "sprites", SandboxState::Broken, None),
        ],
    );
    trail.queue = vec![TaskKey("TRAIL-1".into())];
    let bde = snapshot(
        vec![run("BDE-12", RunPhase::Agent, "bde-12-a1")],
        vec![busy("bde-12-a1", "docker", "BDE-12"), sandbox("dock-1", "docker", SandboxState::Idle, None)],
    );
    let hyf =
        snapshot(vec![run("HYF-4", RunPhase::Publishing, "hyf-4-a1")], vec![busy("hyf-4-a1", "sprites", "HYF-4")]);
    // OPS-1 waits on an answer, its run over: parked on its trail with a flare, its sandbox paused.
    let ops = snapshot(Vec::new(), vec![sandbox("ops-1-a1", "sprites", SandboxState::Paused, Some("OPS-1"))]);
    FactoryItem(FactoryUpdate::Snapshot(vec![
        RepoSnapshot { repo: "o/trailhead".into(), snapshot: trail },
        RepoSnapshot { repo: "o/bde".into(), snapshot: bde },
        RepoSnapshot { repo: "o/hyf".into(), snapshot: hyf },
        RepoSnapshot { repo: "o/ops".into(), snapshot: ops },
    ]))
}

/// The range from a fixed place on its orbit, `closer` times as far back as its framing stands, with the clock it
/// turns by stopped, so the picture is the same each run.
fn look_from(shot: &mut ShotApp, yaw: f32, pitch: f32, closer: f32) {
    settle(shot);
    shot.world_mut().resource_mut::<Time<Virtual>>().pause();
    let distance = shot.world().resource::<Framing>().0.distance * closer;
    *shot.world_mut().resource_mut::<Orbit>() = Orbit::new(yaw, pitch, distance);
    settle(shot);
}

/// Where the range is looked at from first.
const FIRST: (f32, f32) = (0.3, 0.3);

fn close_modals(shot: &mut ShotApp) {
    let world = shot.world_mut();
    let open: Vec<Entity> = world.query_filtered::<Entity, With<ModalRoot>>().iter(world).collect();
    for modal in open {
        world.despawn(modal);
    }
    settle(shot);
}

fn open_settings(shot: &mut ShotApp, page: PageId) {
    shot.world_mut().trigger(OpenSettings { page: Some(page) });
    settle(shot);
    let world = shot.world_mut();
    assert_eq!(world.query::<&SettingsModal>().iter(world).count(), 1, "settings is open");
}

/// A few of the control plane's lines about TRAIL-3's run, a warning and an error among them.
fn log_lines() -> Vec<LogLine> {
    let line = |n: i64, level, task: Option<&str>, message: &str| LogLine {
        ts_ms: 1_767_000_000_000 + n * 7_000,
        level,
        target: "trailhead_control".into(),
        repo: Some("o/r".into()),
        task: task.map(String::from),
        message: message.into(),
    };
    vec![
        line(0, LogLevel::Info, None, "control plane up; 2 sandboxes warm"),
        line(1, LogLevel::Info, Some("TRAIL-3"), "claimed; starting a run in trail-3-a1"),
        line(2, LogLevel::Info, Some("TRAIL-3"), "harness started: claude-code"),
        line(3, LogLevel::Warn, Some("OPS-1"), "paused: waiting on an answer to a question"),
        line(4, LogLevel::Info, Some("TRAIL-3"), "checks: cargo test -p trailhead-shell"),
        line(5, LogLevel::Error, Some("TRAIL-2"), "push refused: the branch moved; retrying after a fetch"),
        line(6, LogLevel::Info, Some("TRAIL-3"), "checks passed; opening a pull request"),
    ]
}

/// A task the factory merged: done, its PR merged by the merger, `at` seconds in.
fn merged(id: &str, key: &str, at_s: u8) -> Value {
    let pr = json!({"repo": {"owner": "o", "name": "r"}, "number": at_s, "url": "https://host/o/r/pull/1"});
    json!({"id": id, "key": key, "title": "merged", "status": "done", "priority": 2, "grade": 2,
        "updated_at": at(at_s), "metadata": {"factory": {"attempt": 1, "pr": pr, "merged": {"by": "merger", "pr": pr}}}})
}

fn go(shot: &mut ShotApp, view: View) {
    shot.world_mut().resource_mut::<NextState<View>>().set(view);
    settle(shot);
}

#[test]
#[ignore = "needs a render adapter: run with `mise run shots`"]
fn shots() {
    // Wide enough for every open column of the board.
    let board = ShotOptions { size: (1680, 900), ..ShotOptions::default() };
    let mut shot = shot(ShellPlugin::new().with(Lookout::new()), board);
    set_connection(&mut shot, Connection::Live);
    fill(&mut shot, snapshot());
    assert_eq!(shot.world().resource::<State<ActiveApp>>().get().0, LOOKOUT);

    save(&mut shot, "board");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "board");
    // At 150%, as Ctrl and = leave it, in the same window: fewer columns fit, and the board scrolls across to them.
    shot.set_options(ShotOptions { text_size: TextSize::nearest(150), ..board });
    save(&mut shot, "board");
    shot.set_options(ShotOptions::default());

    shot.world_mut().resource_mut::<Selection>().0 = Some(Subject::Task(sid("t3")));
    settle(&mut shot);
    save(&mut shot, "inspector");
    shot.set_text_size(TextSize::nearest(150));
    save(&mut shot, "inspector");
    shot.set_text_size(TextSize::DEFAULT);
    shot.world_mut().resource_mut::<Selection>().0 = None;
    settle(&mut shot);

    // Every project in a table, its rows scrolling under the head.
    go(&mut shot, View::Projects);
    save(&mut shot, "projects");
    go(&mut shot, View::Board);

    // The answer form on a question the factory parked on: Send, and Set aside beside it.
    let question = Some((sid("c1"), "Which keys rotate first?".to_string()));
    shot.world_mut().trigger(OpenComposer { key: "OPS-1".into(), answer: question });
    settle(&mut shot);
    save(&mut shot, "answer");
    close_modals(&mut shot);
    shot.world_mut().resource_mut::<Selection>().0 = None;
    settle(&mut shot);

    shot.world_mut().write_message(factory());
    settle(&mut shot);
    // Lookout's pages in the shell's settings: the factory's state, and its log following a run.
    open_settings(&mut shot, FACTORY_SETTINGS);
    save(&mut shot, "settings-factory");
    open_settings(&mut shot, LOGS_SETTINGS);
    shot.world_mut().write_message(LogItem(LogUpdate::Backlog(log_lines())));
    settle(&mut shot);
    save(&mut shot, "settings-logs");
    close_modals(&mut shot);

    // Wide enough for the camps and both columns of waypoints.
    shot.set_size((1440, 800));
    go(&mut shot, View::Map);
    shot.world_mut().resource_mut::<NextState<MapMode>>().set(MapMode::Flat);
    settle(&mut shot);
    save(&mut shot, "map");
    shot.set_text_size(TextSize::nearest(150));
    save(&mut shot, "map");
    shot.set_text_size(TextSize::DEFAULT);

    // The range, a peak for each project the factory works, with a hiker for each run, by night and by day, and from
    // higher up round the far side, where the peaks hide some of them and their labels.
    shot.world_mut().write_message(climbing());
    // Ready work under TRAIL's queue task, waiting its turn at the foot of TRAIL's trail: four in line, the fifth
    // further back than the line shows.
    for (i, priority) in [2, 1, 3, 2, 4].into_iter().enumerate() {
        let id = format!("q{i}");
        let task = json!({"id": id, "key": format!("TRAIL-{}", 20 + i), "title": "queued", "status": "open",
            "priority": priority, "grade": 2, "parent_id": sid("t1")});
        shot.world_mut().spawn(Mirrored(fixture::task(task)));
    }
    // The last few merges, standing at the resort.
    for i in 0..4_u8 {
        shot.world_mut().spawn(Mirrored(fixture::task(merged(&format!("m{i}"), &format!("TRAIL-{}", 30 + i), i))));
    }
    shot.world_mut().resource_mut::<NextState<MapMode>>().set(MapMode::Peak);
    look_from(&mut shot, FIRST.0, FIRST.1, 1.0);
    save(&mut shot, "peak");
    // At 150% the labels still sit by their hikers: the scene keeps its size, the labels are placed in UI pixels.
    shot.set_text_size(TextSize::nearest(150));
    save(&mut shot, "peak");
    shot.set_text_size(TextSize::DEFAULT);
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "peak");
    shot.set_theme(ShotTheme::Dark);
    look_from(&mut shot, 3.6, 0.7, 0.8);
    save(&mut shot, "peak-above");
    // As far back and as far toward the sun as the camera goes: still under the sky, the sun and stars beyond it.
    look_from(&mut shot, FIRST.0, 0.12, 1.0);
    {
        let mut orbit = shot.world_mut().resource_mut::<Orbit>();
        orbit.zoom(-100.0, 0.0);
        orbit.pan_by(Vec2::new(0.0, 1e6), 0.0);
    }
    settle(&mut shot);
    save(&mut shot, "peak-far");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "peak-far");
    shot.set_theme(ShotTheme::Dark);
    // Close on TRAIL's trail, its hikers lined up by phase under the cairns.
    let trail = shot.world().resource::<Shown>().range.peak("TRAIL").map(|p| p.spot.center).unwrap();
    look_at_peak(&mut shot, trail);
    save(&mut shot, "peak-trail");
    // The pointer on TRAIL-4, which says more of its run, and on the cairn where checks begin, which names it.
    shot.world_mut().resource_mut::<HikerHover>().0 = Some("TRAIL-4".into());
    let cairn = {
        let world = shot.world_mut();
        let mut q = world.query::<(&MilestoneOf, &GlobalTransform)>();
        let mut checks: Vec<Vec3> =
            q.iter(world).filter(|(m, _)| m.0 == "Checks").map(|(_, at)| at.translation()).collect();
        checks.sort_by(|a, b| a.x.total_cmp(&b.x));
        checks.last().copied().expect("TRAIL's cairn")
    };
    shot.world_mut().resource_mut::<PointedAt>().0 = Some(("Checks".into(), cairn));
    settle(&mut shot);
    save(&mut shot, "peak-pointed");
    shot.world_mut().resource_mut::<HikerHover>().0 = None;
    shot.world_mut().resource_mut::<PointedAt>().0 = None;
    // TRAIL-6's review asks for changes: a burst on the ridge where it heard, and it walks back down to the agent.
    shot.world_mut().write_message(climbing_with(RunPhase::Agent));
    settle(&mut shot);
    save(&mut shot, "peak-verdict");
    // BDE-13 merges: BDE's flag goes up and it rides a cabin down to the resort, seen here halfway down.
    shot.world_mut().spawn(Mirrored(fixture::task(merged("b13", "BDE-13", 9))));
    settle(&mut shot);
    let now = shot.world().resource::<Time>().elapsed_secs();
    for ride in &mut shot.world_mut().resource_mut::<Rides>().0 {
        ride.started = now - FLAG_SECS - RIDE_SECS * 0.5;
    }
    let resort = resort_at(&shot.world().resource::<Shown>().range);
    let mut framing = *shot.world().resource::<Framing>();
    framing.0.look_at = Vec3::new(resort.x + 9.0, 5.0, resort.y - 6.0);
    shot.world_mut().insert_resource(framing);
    *shot.world_mut().resource_mut::<Orbit>() = Orbit::new(0.35, 0.3, 30.0);
    settle(&mut shot);
    save(&mut shot, "peak-resort");
    // The basecamps close up, from just above the valley floor: Sprites' tents lit, frosted, paused, idle and fallen
    // in, Docker's beside it, and the paths from them to the trails.
    let sprites = shot.world().resource::<Camps>().0.iter().find(|c| c.target == "sprites").map(|c| c.at).unwrap();
    let mut framing = *shot.world().resource::<Framing>();
    framing.0.look_at = Vec3::new(sprites.x, 1.5, sprites.y - 3.0);
    shot.world_mut().insert_resource(framing);
    *shot.world_mut().resource_mut::<Orbit>() = Orbit::new(0.25, 0.42, 16.0);
    settle(&mut shot);
    save(&mut shot, "peak-basecamp");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "peak-basecamp");
    shot.set_theme(ShotTheme::Dark);

    // The filter open, Operations and Haunt Your Friends hidden: the range closes up round the rest.
    for key in ["OPS", "HYF"] {
        shot.world_mut().resource_mut::<ProjectChoices>().0.insert(key.into(), false);
    }
    look_from(&mut shot, FIRST.0, FIRST.1, 1.0);
    let button = {
        let world = shot.world_mut();
        let root = world.query_filtered::<Entity, With<FilterMenu>>().single(world).expect("the filter");
        world.get::<Children>(root).unwrap()[0]
    };
    shot.world_mut().trigger(MenuEvent { source: button, action: MenuAction::Toggle });
    settle(&mut shot);
    save(&mut shot, "peak-filtered");
    shot.world_mut().trigger(MenuEvent { source: button, action: MenuAction::CloseAll });
    settle(&mut shot);

    // One peak alone, and then a crowded range of eight: the framing holds both.
    for key in ["BDE", "SHOP"] {
        shot.world_mut().resource_mut::<ProjectChoices>().0.insert(key.into(), false);
    }
    look_from(&mut shot, FIRST.0, FIRST.1, 1.0);
    save(&mut shot, "peak-one");
    shot.world_mut().resource_mut::<ProjectChoices>().0.clear();
    for (id, key, name) in [("p6", "APPS", "Apps"), ("p7", "TUG", "Tugboat"), ("p8", "WIKI", "Wiki")] {
        let project = json!({"id": id, "key": key, "name": name, "metadata": {"factory": {"repo": format!("o/{id}")}}});
        shot.world_mut().spawn(Mirrored(fixture::project(project)));
    }
    shot.world_mut().resource_mut::<ProjectChoices>().0.insert("SHOP".into(), true);
    look_from(&mut shot, FIRST.0, FIRST.1, 1.0);
    save(&mut shot, "peak-many");
}

const CLOSE_PITCH: f32 = 0.3;

/// The camera brought close to one peak, its summit in the middle.
fn look_at_peak(shot: &mut ShotApp, center: Vec2) {
    let mut framing = *shot.world().resource::<Framing>();
    framing.0.look_at = Vec3::new(center.x, framing.0.look_at.y, center.y);
    shot.world_mut().insert_resource(framing);
    *shot.world_mut().resource_mut::<Orbit>() = Orbit::new(0.15, CLOSE_PITCH, 26.0);
    settle(shot);
}

/// A plan: a parent and its subtasks, a chain into a diamond, one finished, one waiting on a task outside the plan,
/// one ungraded with a subtask of its own, and one standing alone.
fn plan() -> Snapshot {
    let mut snapshot = snapshot();
    let mut sub = |id: &str, key: &str, title: &str, status: &str, grade: Option<i64>, blocked_by: &[&str]| {
        let mut t = task(id, key, title, status, 2);
        t["parent_id"] = json!(sid("g0"));
        t["grade"] = json!(grade);
        t["blocked_by"] = json!(blocked_by.iter().map(|b| sid(b)).collect::<Vec<_>>());
        snapshot.tasks.push(t);
    };
    sub("g1", "TRAIL-21", "A README saying what the todo app is for", "done", Some(1), &[]);
    sub("g2", "TRAIL-22", "The todo list's model and its store", "in_review", Some(2), &["g1"]);
    sub("g3", "TRAIL-23", "Adding a todo from the field under the list", "in_progress", Some(2), &["g2"]);
    sub("g4", "TRAIL-24", "Checking a todo off, and the done ones folding away", "open", Some(2), &["g2", "t4"]);
    sub("g5", "TRAIL-25", "Shots of the list empty, short and long", "open", None, &["g3", "g4"]);
    sub("g6", "TRAIL-26", "Name the app in the shell's rail", "open", Some(1), &[]);
    snapshot.tasks.push(task("g0", "TRAIL-20", "Plan: a todo app", "open", 2));
    let mut nested = task("g7", "TRAIL-27", "Under TRAIL-25: a long list scrolls", "open", 3);
    nested["parent_id"] = json!(sid("g5"));
    snapshot.tasks.push(nested);
    snapshot
}

#[test]
#[ignore = "needs a render adapter: run with `mise run shots`"]
fn graph() {
    let mut shot =
        shot(ShellPlugin::new().with(Lookout::new()), ShotOptions { size: (1440, 800), ..ShotOptions::default() });
    set_connection(&mut shot, Connection::Live);
    fill(&mut shot, plan());
    shot.world_mut().trigger(OpenGraph(sid("g0")));
    settle(&mut shot);
    save(&mut shot, "graph");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "graph");
    shot.set_theme(ShotTheme::Dark);
    shot.set_text_size(TextSize::nearest(150));
    save(&mut shot, "graph");
}

/// A spec task waiting on the reader: a plan of four tasks the planner proposes grades for (one already graded by
/// hand), and the conversation so far, a question answered and a new one open.
fn spec_plan() -> Snapshot {
    let mut snapshot = snapshot();
    snapshot.users.push(user_json(json!({"id": "u1", "name": "lane"})));
    snapshot.agents.push(agent_json(json!({"id": "a9", "name": "factory/planner"})));
    let mut spec = task("s0", "TRAIL-30", "Plan: a todo app", "needs_input", 2);
    spec["created_by"] = json!(sid("u1"));
    spec["description"] = json!(
        "A todo app in the shell: a list of todos, a field under it to add one, a check to finish one, and the \
         finished ones folded away under the list. It keeps its list in the app's local store, so it outlives a \
         restart, and it needs nothing from the server."
    );
    spec["metadata"] = json!({"plan": {"spec": {"model": "opus"}}});
    snapshot.tasks.push(spec);
    let mut sub =
        |id: &str, key: &str, title: &str, grade: Option<i64>, proposed: Option<(i64, &str)>, after: &[&str]| {
            let mut t = task(id, key, title, "open", 2);
            t["parent_id"] = json!(sid("s0"));
            t["grade"] = json!(grade);
            t["blocked_by"] = json!(after.iter().map(|b| sid(b)).collect::<Vec<_>>());
            if let Some((g, why)) = proposed {
                t["metadata"] = json!({"plan": {"proposed": {"grade": g, "why": why}}});
            }
            snapshot.tasks.push(t);
        };
    sub("s1", "TRAIL-31", "The app's README: what it is for", Some(1), None, &[]);
    sub("s2", "TRAIL-32", "The list's model and its local store", None, Some((2, "new code, one crate")), &["s1"]);
    sub("s3", "TRAIL-33", "Adding a todo from the field", None, Some((2, "a view and its field")), &["s2"]);
    sub("s4", "TRAIL-34", "Shots of the list empty, short and long", None, None, &["s3"]);
    snapshot
}

/// The conversation on `s0`, as comments off the stream.
fn spec_thread(shot: &mut ShotApp) {
    let said = |n: u8, id: &str, kind: &str, by: &str, body: &str, resolved: bool| {
        let mut c =
            json!({"id": id, "task_id": "s0", "kind": kind, "author_id": by, "body": body, "created_at": at(n)});
        if resolved {
            c["resolved_at"] = json!(at(n + 1));
        }
        sync_event(json!({"id": 200 + i64::from(n), "entity": "comment", "entity_id": sid(id),
                          "kind": "comment.created", "after": comment_json(c)}))
    };
    let thread = [
        said(1, "q1", "question", "a9", "Should finished todos stay on the list, or be cleared away?", true),
        said(2, "n1", "note", "u1", "Keep them, folded away under the list.", false),
        said(
            3,
            "n2",
            "note",
            "a9",
            "I've drawn up four tasks, one PR each, in the order they build on each other.",
            false,
        ),
        said(4, "q2", "question", "a9", "Is grade 2 right for the store, or should a person review it?", false),
    ];
    for item in thread {
        feed(shot, item);
    }
}

#[test]
#[ignore = "needs a render adapter: run with `mise run shots`"]
fn plan_view() {
    let mut shot =
        shot(ShellPlugin::new().with(Lookout::new()), ShotOptions { size: (1440, 800), ..ShotOptions::default() });
    set_connection(&mut shot, Connection::Live);
    let me = ApiAccess { base: String::new(), token: String::new(), user: "lane".into(), user_id: sid("u1") };
    shot.world_mut().insert_resource(Api(me));
    fill(&mut shot, spec_plan());
    spec_thread(&mut shot);
    shot.world_mut().trigger(OpenGraph(sid("s0")));
    settle(&mut shot);
    save(&mut shot, "plan");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "plan");
    shot.set_theme(ShotTheme::Dark);
    // TRAIL-33's menu open, then its "Depends on…".
    let item = |shot: &mut ShotApp, edit: NodeEdit| {
        let world = shot.world_mut();
        let mut q = world.query::<(Entity, &NodeAct)>();
        q.iter(world).find(|(_, a)| a.id == sid("s3") && a.edit == edit).map(|(e, _)| e).unwrap()
    };
    let split = item(&mut shot, NodeEdit::Split);
    let popup = shot.world().get::<ChildOf>(split).unwrap().parent();
    let root = shot.world().get::<ChildOf>(popup).unwrap().parent();
    let button = shot.world().get::<Children>(root).unwrap()[0];
    shot.world_mut().trigger(MenuEvent { source: button, action: MenuAction::Toggle });
    settle(&mut shot);
    save(&mut shot, "plan-menu");
    shot.world_mut().trigger(MenuEvent { source: button, action: MenuAction::CloseAll });
    let depends = item(&mut shot, NodeEdit::DependsOn);
    shot.world_mut().trigger(Activate { entity: depends });
    settle(&mut shot);
    save(&mut shot, "plan-depends");
}

/// Presses the mouse at `at` (logical pixels in the shot's image), moves it by `drag`, and lets go.
fn press_and_release(shot: &mut ShotApp, at: Vec2, drag: Vec2) {
    use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
    let world = shot.world_mut();
    let target = world.query_filtered::<&bevy::camera::RenderTarget, With<Camera2d>>().single(world).unwrap();
    let target = target.normalize(None).expect("the shot's image");
    let input = |position: Vec2, action| {
        PointerInput::new(PointerId::Mouse, Location { target: target.clone(), position }, action)
    };
    let steps = [
        input(at, PointerAction::Move { delta: Vec2::ZERO }),
        input(at, PointerAction::Press(PointerButton::Primary)),
        input(at + drag, PointerAction::Move { delta: drag }),
        input(at + drag, PointerAction::Release(PointerButton::Primary)),
    ];
    for step in steps {
        shot.world_mut().write_message(step);
        settle(shot);
    }
}

/// Where `key`'s hiker stands on screen, through the range's camera.
fn on_screen(shot: &mut ShotApp, key: &str) -> Vec2 {
    let world = shot.world_mut();
    let hiker = world
        .query::<(&HikerOf, &GlobalTransform)>()
        .iter(world)
        .find(|(h, _)| h.0 == key)
        .map(|(_, at)| at.translation() + Vec3::Y * 0.4)
        .expect("a hiker for the run");
    let (camera, eye) =
        world.query_filtered::<(&Camera, &GlobalTransform), With<Camera3d>>().single(world).expect("the peak's camera");
    camera.world_to_viewport(eye, hiker).expect("the hiker is in view")
}

/// Clicks on the peak go through the UI over it to the meshes, with Bevy's mesh picking: a hiker opens its task, and
/// a drag that ends on one turns the camera instead.
#[test]
#[ignore = "needs a render adapter: run with `mise run shots`"]
fn clicking_a_hiker_opens_its_task_and_dragging_turns_the_camera() {
    let mut shot = shot(ShellPlugin::new().with(Lookout::new()), ShotOptions::default());
    // Bevy's pointer rays are made only where there is a primary window, though the cameras draw into the shot's
    // image; one that is never opened stands in for it.
    shot.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow));
    set_connection(&mut shot, Connection::Live);
    fill(&mut shot, snapshot());
    shot.world_mut().write_message(climbing());
    go(&mut shot, View::Map);
    let close = |shot: &mut ShotApp| {
        settle(shot);
        shot.world_mut().resource_mut::<Time<Virtual>>().pause();
        let trail = shot.world().resource::<Shown>().range.peak("TRAIL").map(|p| p.spot.center).unwrap();
        look_at_peak(shot, trail);
    };
    close(&mut shot);
    let hiker = on_screen(&mut shot, "TRAIL-6");

    press_and_release(&mut shot, hiker, Vec2::new(0.0, 60.0));
    assert_eq!(shot.world().resource::<Selection>().0, None, "a drag opens nothing");
    assert_ne!(shot.world().resource::<Orbit>().pitch, CLOSE_PITCH, "and tips the camera");

    close(&mut shot);
    press_and_release(&mut shot, hiker, Vec2::ZERO);
    assert_eq!(shot.world().resource::<Selection>().0, Some(Subject::Task(sid("t6"))), "TRAIL-6 is open");

    // Its modal now covers the peak: a click on another hiker lands on the modal, not on the hiker under it.
    let other = on_screen(&mut shot, "TRAIL-7");
    press_and_release(&mut shot, other, Vec2::ZERO);
    assert_ne!(shot.world().resource::<Selection>().0, Some(Subject::Task(sid("t7"))), "the UI on top wins");
    shot.world_mut().resource_mut::<Selection>().0 = None;
    settle(&mut shot);
    press_and_release(&mut shot, other, Vec2::ZERO);
    assert_eq!(shot.world().resource::<Selection>().0, Some(Subject::Task(sid("t7"))), "with the modal shut it opens");
}

/// A small window's screenshot, drawn in memory: a header bar, a sidebar and rows, and in the after a new row in the
/// accent and a wider sidebar, so the two differ where a person would look.
fn screen(after: bool, tint: [u8; 3]) -> Vec<u8> {
    let (w, h) = (480u32, 300u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let sidebar = if after { 140 } else { 110 };
    for y in 0..h {
        for x in 0..w {
            let px = if y < 36 {
                tint
            } else if x < sidebar {
                [44, 48, 56]
            } else if (60..280).contains(&y) && (y - 60) % 44 < 30 && x > sidebar + 20 && x < w - 20 {
                let row = (y - 60) / 44;
                if after && row == 2 { [232, 140, 60] } else { [70, 76, 88] }
            } else {
                [30, 32, 38]
            };
            rgba.extend([px[0], px[1], px[2], 255]);
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut wr| wr.write_image_data(&rgba)).expect("encoding into memory");
    bytes
}

fn picture_json(id: &str, name: &str, role: Option<&str>, set: &str, sha: &str, at_n: u8) -> Value {
    trailhead_shell::fixture::attachment_json(json!({
        "id": id, "task_id": "t4", "name": name, "role": role, "set": set, "sha256": sha,
        "width": 480, "height": 300, "created_at": at(at_n),
    }))
}

/// What the server answers for a picture's hash.
type Served = (&'static str, Result<Vec<u8>, String>);

/// TRAIL-4's pictures: a run with a changed view, a new one, a removed one and an unchanged one, and an older run whose
/// two pictures are one still loading and one that failed (the kit's other two states).
fn with_pictures(mut snapshot: Snapshot) -> (Snapshot, Vec<Served>) {
    let set = "run-0193";
    snapshot.tasks[3]["attachments"] = json!([
        picture_json("f1", "board", Some("before"), set, "board-before", 10),
        picture_json("f2", "board", Some("after"), set, "board-after", 11),
        picture_json("f3", "inbox", Some("after"), set, "inbox-after", 11),
        picture_json("f4", "ask", Some("before"), set, "ask-before", 10),
        picture_json("f5", "map", Some("before"), set, "map", 10),
        picture_json("f6", "map", Some("after"), set, "map", 11),
        picture_json("f7", "board", Some("after"), "run-0188", "old-loading", 2),
        picture_json("f8", "inbox", Some("after"), "run-0188", "old-failed", 2),
    ]);
    let bytes = vec![
        ("board-before", Ok(screen(false, [60, 90, 160]))),
        ("board-after", Ok(screen(true, [60, 90, 160]))),
        ("inbox-after", Ok(screen(true, [40, 130, 90]))),
        ("ask-before", Ok(screen(false, [150, 70, 120]))),
        ("map", Ok(screen(false, [120, 110, 60]))),
        ("old-failed", Err("404 not_found".into())),
    ];
    (snapshot, bytes)
}

/// Answers every read of a picture the shot has asked for, as the server would, until none is left but the one kept
/// loading.
fn answer_pictures(shot: &mut ShotApp, bytes: &[Served]) {
    for _ in 0..6 {
        for (sha, result) in bytes {
            let reply = PictureBytes { sha256: sha.to_string(), result: result.clone() };
            shot.world_mut().write_message(reply);
        }
        settle(shot);
    }
}

/// The thumbnail showing the picture with this hash.
fn thumbnail(shot: &mut ShotApp, sha: &str) -> Entity {
    let world = shot.world_mut();
    let frame = world
        .query::<(Entity, &WantsPicture)>()
        .iter(world)
        .find(|(_, w)| w.0.sha256 == sha)
        .map(|(e, _)| e)
        .expect("a thumbnail for it");
    world.get::<ChildOf>(frame).expect("a thumbnail's frame is in it").parent()
}

#[test]
#[ignore = "needs a render adapter: run with `mise run shots`"]
fn pictures() {
    // Tall enough for the older run under the newer one.
    let tall = ShotOptions { size: (1280, 1300), ..ShotOptions::default() };
    let mut shot = shot(ShellPlugin::new().with(Lookout::new()), tall);
    set_connection(&mut shot, Connection::Live);
    let (snapshot, bytes) = with_pictures(snapshot());
    fill(&mut shot, snapshot);
    // TRAIL-4's card says it has pictures.
    save(&mut shot, "pictures-card");
    shot.world_mut().resource_mut::<Selection>().0 = Some(Subject::Task(sid("t4")));
    settle(&mut shot);
    answer_pictures(&mut shot, &bytes);
    save(&mut shot, "pictures");
    shot.set_theme(ShotTheme::Light);
    save(&mut shot, "pictures");
    shot.set_theme(ShotTheme::Dark);

    shot.world_mut().resource_mut::<OpenFolds>().0.insert("run-0193".into());
    settle(&mut shot);
    answer_pictures(&mut shot, &bytes);
    save(&mut shot, "pictures-unchanged");

    // The large view of the changed pair: side by side, then each alone in the same place.
    let board = thumbnail(&mut shot, "board-after");
    shot.world_mut().trigger(Activate { entity: board });
    settle(&mut shot);
    save(&mut shot, "picture-view");
    let world = shot.world_mut();
    let groups: Vec<(Entity, usize)> =
        world.query::<(Entity, &ButtonGroup, &Children)>().iter(world).map(|(e, _, c)| (e, c.len())).collect();
    let (shown, _) = *groups.iter().find(|(_, n)| *n == 3).expect("the pair's group: both, before, after");
    for (index, view) in [(1, "picture-view-before"), (2, "picture-view-after")] {
        // Pressed as a person presses it, so the group shows the choice too.
        let option = shot.world().get::<Children>(shown).expect("the group's options")[index];
        shot.world_mut().trigger(Activate { entity: option });
        settle(&mut shot);
        save(&mut shot, view);
    }
    shot.set_text_size(TextSize::nearest(150));
    save(&mut shot, "picture-view-after");
    shot.set_text_size(TextSize::DEFAULT);
    let (fit, _) = *groups.iter().find(|(_, n)| *n == 2).expect("the group of Fit and Actual size");
    let actual = shot.world().get::<Children>(fit).expect("the group's options")[1];
    shot.world_mut().trigger(Activate { entity: actual });
    settle(&mut shot);
    save(&mut shot, "picture-view-actual");
}
