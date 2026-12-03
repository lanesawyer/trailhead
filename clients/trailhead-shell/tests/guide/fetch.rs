//! An app that reads what the mirror doesn't hold, a task's detail, with a `Fetch` of its own.

use bevy::prelude::*;
use trailhead_shell::client::http::NewTask;
use trailhead_shell::testing::server::{Server, live};
use trailhead_shell::testing::until;
use trailhead_shell::{AppObservers, Manifest, ShellApp, ShellPlugin};
use trailhead_ui::Icon;

use crate::MY_APP;

struct Detail;

impl ShellApp for Detail {
    fn manifest(&self) -> Manifest {
        Manifest { id: MY_APP, name: "Detail", icon: Icon::Info }
    }

    // region: build
    fn build(&self, app: &mut App) {
        app.add_message::<DetailReply>()
            .init_resource::<Shown>()
            .add_background_observer(ask)
            .add_systems(Update, take_replies);
    }
    // endregion: build
}

/// Shows the detail of the task with this key. The page triggers it; a test can trigger it with no page.
#[derive(Event)]
struct ShowDetail(String);

// region: fetch
use trailhead_shell::connection::{Connection, SendNet};
use trailhead_shell::model::{TaskDetail, TaskKey};
use trailhead_shell::net::{Fetch, NetCommand};

#[derive(Message, Debug, Clone)]
pub struct DetailReply {
    pub seq: u64,
    pub result: Result<Box<TaskDetail>, String>,
}

fn read(seq: u64, key: String) -> Fetch {
    Fetch::new(move |api| {
        let key = key.clone();
        async move {
            let result = match api {
                Some(api) => api.show_task(&TaskKey(key)).await.map(Box::new).map_err(|e| e.chain()),
                None => Err("not connected".into()),
            };
            DetailReply { seq, result }
        }
    })
}

/// The detail asked for last, and what came back for it.
#[derive(Resource, Default)]
struct Shown {
    seq: u64,
    detail: Option<Result<Box<TaskDetail>, String>>,
}

/// Asks for a task's detail, while live.
fn ask(show: On<ShowDetail>, link: Res<State<Connection>>, mut shown: ResMut<Shown>, mut net: MessageWriter<SendNet>) {
    if *link.get() == Connection::Live {
        shown.seq += 1;
        net.write(SendNet(NetCommand::Fetch(read(shown.seq, show.0.clone()))));
    }
}

/// Keeps the answer to the last ask; an answer to an older one is stale.
fn take_replies(mut replies: MessageReader<DetailReply>, mut shown: ResMut<Shown>) {
    for reply in replies.read() {
        if reply.seq == shown.seq {
            shown.detail = Some(reply.result.clone());
        }
    }
}
// endregion: fetch

#[tokio::test(flavor = "multi_thread")]
async fn a_fetch_reads_the_task_and_answers_with_the_apps_own_message() {
    let server = Server::new().await;
    let new = NewTask { project: "TRAIL".into(), title: "Read me".into(), ..Default::default() };
    let key = server.client().create_task(&new).await.unwrap().task.key.0;
    let mut shell = live(&server, ShellPlugin::new().with(Detail)).await;

    shell.world_mut().trigger(ShowDetail(key));
    until(&mut shell, "the detail", |a| a.world().resource::<Shown>().detail.is_some()).await;
    let shown = shell.world().resource::<Shown>();
    let detail = shown.detail.as_ref().unwrap().as_ref().expect("the task's detail");
    assert_eq!(detail.task.title, "Read me");
}
