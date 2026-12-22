# Writing an app for the Trailhead shell

This is the guide for writing an app that runs in the Trailhead shell: what an app may be, the contract it is written
against, how it reaches the server, and how it is tested. It lives in the `trailhead-shell` crate so that it matches the
revision you build against: an apps repo that pins `trailhead` at a git revision reads the copy cargo checked out at
that revision (`~/.cargo/git/checkouts/trailhead-*/<rev>/clients/trailhead-shell/GUIDE.md`). If this file and the code
disagree, the code is right and this file has a bug.

Everything an app draws comes from the `trailhead-ui` kit, and how views are built is in the kit's own guide,
`clients/trailhead-ui/GUIDE.md`. Read it before writing a view. The design behind the shell is
`docs/app-platform.md` in the `trailhead` repo.

The code in this guide is the text of files cargo builds and tests: the small apps in `tests/guide/` (each with tests
that run it), the example app and the desktop binary. A block marked with `<!-- shown: <path>#<region> -->` just
before it (an HTML comment, so it doesn't render) shows the file at `<path>`, from this directory, between its
`// region: <region>` and `// endregion: <region>` lines, without the marker lines and its indentation; a region in
several pieces is shown a blank line apart. `tests/guide/main.rs` fails when a block differs from its file, or when a
`rust` block shows no file, so change the file and copy its text here.

## 1. What an app is, and what it may not be

An app is:

- **A Rust crate** that exposes one type implementing `trailhead_shell::ShellApp`, which names the app in a `Manifest`
  and adds its plugins to the Bevy app. It is compiled into the shell's binary: a change to an app is a rebuild and a
  relaunch.
- **Built only from the kit.** Its views use `trailhead-ui` and nothing else for UI: no `bevy::feathers`, no hand-made
  controls, no color literals. When it needs something the kit lacks, the kit grows; the app does not work around it
  (the kit's guide, section 1).
- **A client of the Trailhead API only.** It reads the tasks and projects the shell mirrors, and the records of its
  own collections in the app data store, makes reads of its own through the shell's connection, and writes through
  the shell's commands. It never touches the server's database or
  `trailhead-core`.
- **Without file, network or process access of its own.** No `std::fs`, `std::net` or `std::process`, and no `unsafe`.
  What it keeps on this machine goes in the `LocalStore`, which the shell writes; what it reads and writes on the
  server goes through the shell's connection. An app holds no credentials.

These limits are enforced by the shell's lint (`trailhead_shell::lint`), which an app runs over its sources from one
test, beside the kit's design-system rules. The lint also finds a bare `add_observer`, which hears other apps' events
(section 3, "Gate the observers too"). `clients/trailhead-app-example/tests/design_system.rs` shows how it is run;
copy it. A finding is fixed, not allowed: an `Allowed` entry is for a real exception, with its reason, and one that no
longer finds anything fails the test.

Lookout, the factory's app, is the other app in the `trailhead` repo, and the worked patterns below point into it.
The example app (section 8) is the one to copy.

## 2. The contract: `ShellApp`

<!-- shown: src/lib.rs#shell-app -->
```rust
pub trait ShellApp: Send + Sync + 'static {
    fn manifest(&self) -> Manifest;

    /// Adds the app's state, resources and logic. Runs headless, so tests build an app without a window.
    fn build(&self, app: &mut App);

    /// Adds what spawns and draws. Only a windowed shell calls it, after [`ShellApp::build`].
    fn build_ui(&self, _app: &mut App) {}

    /// Paints the app's own tokens onto the theme every app shares: the colors that encode its data
    /// (`Theme::paint`) and its aliases of the kit's meanings (`Theme::alias`).
    fn paint(&self, _theme: &mut Theme) {}

    /// The app's work on the net thread while a control plane is held, such as a stream of its own. A connected
    /// shell takes them once, before it calls [`ShellApp::build`]; they report over the app's own channels, whose
    /// other ends the app adds in `build`.
    fn link_jobs(&self) -> Vec<Box<dyn LinkJob>> {
        Vec::new()
    }

    /// The app's pages in the shell's settings, listed under its name after the shell's own. The shell takes them
    /// once, after [`ShellApp::build`]; each page's fill runs when the page is shown ([`settings::SettingsPage`]).
    fn settings_pages(&self) -> Vec<SettingsPage> {
        Vec::new()
    }

    /// What the app keeps in the app data store: its `collections.toml`, and the collections it reads, each with the
    /// type its records' data deserializes into. A connected shell mirrors them ([`records`]); the shell takes them
    /// once, before [`ShellApp::build`]. Nothing by default.
    fn collections(&self) -> Collections {
        Collections::none()
    }
}
```

`Shell::run` calls `paint` first, when it builds the theme; a headless test, which builds no theme, never calls it.
`ShellPlugin` (which `Shell` wraps) calls the rest in the order below when the Bevy app is built:

| Method | When the shell calls it | What belongs in it |
| --- | --- | --- |
| `manifest` | First, for every app, before any app's `build`. | `Manifest { id: AppId, name: &'static str, icon: Icon }`. `id` is the app's name in code (lowercase, never changed once the app has stored anything): its `ActiveApp` value and its `LocalStore` file are keyed by it. `shell` is taken, and two apps may not share an id. `name` is what a person sees on the rail; `icon` is its button there. |
| `paint` | Before the others, from `Shell::run` (through `ShellPlugin::theme`), once for each app, onto one `Theme::new()` all apps share. | The app's own tokens: `Theme::paint` for colors that encode its data, `Theme::alias` for a token of its own that wears one of the kit's meanings. Nothing else. |
| `link_jobs` | Once, before `build`, and only when the shell is connected. The jobs are handed to the net thread. | The app's own work on the net thread while a control plane is held (section 6). Most apps have none and leave the default. |
| `build` | For every app, after the shell has inserted `Apps`, the `LocalStore` and the `ActiveApp` state, and after the connection's plugin when there is one. Headless tests call it too. | The app's state, resources, messages and logic: the plugins that run under `MinimalPlugins`. Read what the `LocalStore` kept here (`app.world().resource::<LocalStore>()`). Observers of the app's own events go here, added with `add_background_observer` (section 3). |
| `build_ui` | Only in a windowed shell, after every app's `build` and after the shell's rail. | What spawns and draws: `OnEnter`/`OnExit` systems that spawn and despawn the app's pages, the systems that keep them in step, the observers of `Activate`, `Picked` and the like, added with `add_app_observer` (section 3). |
| `settings_pages` | Once, after every app's `build`, headless too; before `build_ui`. | The app's pages in the shell's settings modal, listed under the app's name (below, "Settings pages"). Most apps have none and leave the default. |
| `collections` | Once, before `build`, headless too. | What the app keeps in the app data store: its `collections.toml` and the collections it reads, each with its Rust type (section 6, "An app's own data"). An app that keeps nothing leaves the default. |

The split between `build` and `build_ui` is the kit's rule that logic and drawing are separate plugins: everything an
app decides is testable without a window, and only what draws needs one.

### Settings pages

The window has one settings modal, the shell's: a gear at the rail's foot opens it, as Ctrl and `,` (Cmd on macOS) do
from anywhere. Its pages are listed down its side: the shell's own first, under Trailhead (Appearance: the theme, the
text size and how the window switches apps; Notifications, how the person wants to be told; Connection; Server, the
server's user config; Connectors, the connectors the server runs for the apps; About), then each app's under the
app's name, in the order of the rail, whichever app is shown. An app does not open a settings modal of its own; it adds
pages to this one. The example app's page, Count (`trailhead_shell::settings::{PageId, SettingsPage}`):

<!-- shown: ../trailhead-app-example/src/lib.rs#settings -->
```rust
/// The app's page in the shell's settings: `OpenSettings { page: Some(COUNT_SETTINGS) }` opens it.
pub const COUNT_SETTINGS: PageId = PageId::new(EXAMPLE, "count");

/// The settings page's button.
#[derive(Component, Clone, Default)]
struct ResetButton;

/// Fills the settings page, given its box when it is shown: one setting, a button that resets the count.
fn count_settings(In(page): In<Entity>, mut commands: Commands) {
    let control = bsn_list! {
        @button("Reset the count", None, ButtonKind::Normal)
        ResetButton
        Node { align_self: AlignSelf::FlexStart }
    };
    let note = "Sets the count of presses back to nothing, here and in what the shell keeps.";
    commands.spawn_scene(setting("Count", note, control)).insert(ChildOf(page));
}
```

and in its `impl ShellApp`:

<!-- shown: ../trailhead-app-example/src/lib.rs#settings-pages -->
```rust
fn settings_pages(&self) -> Vec<SettingsPage> {
    vec![SettingsPage::new(COUNT_SETTINGS.key, "Count", count_settings)]
}
```

- `SettingsPage::new(key, title, fill)`: `key` names the page among the app's (`PageId::new(app_id, key)`), `title` is
  its tab, and `fill` is any system taking `In<Entity>`, so it reads what it needs (`Res<..>`, the `LocalStore`) to
  spawn the page as it is now. Fill the page with the kit's settings widgets only (`setting`, `setting_toggle`,
  `spawn_settings_section`), never bare toggles or fields.
- Typing in the modal's search field shows the settings that match from every page, each page under its title: a
  setting whose label or note holds every word typed, all of a section whose heading does, and all of a page whose
  title or app name does. A page gets this by being built from the kit's `setting`, `setting_toggle` and
  `spawn_settings_section`, which carry the words they are found by; anything else on a page (a row of buttons, a
  notice) shows with its section or page. What a page hides itself stays hidden and is found by nothing, as long as the
  system that hides it runs before `UiPlace` and sets it every frame, not only on a change. While a search shows, every page is filled at once, so a page's `fill`
  and the systems that keep it current must not assume it is the only page there.
- The page is spawned when it is shown and despawned when another is picked or the modal closes, so keep what it shows
  current from a system of the app's (in `build_ui`) that finds the page's controls by the app's markers and updates
  them in place; it does nothing while the page isn't there. What a control does is an observer of the app's, checking
  the entity is its own, as anywhere, and added with `add_background_observer`: the settings open over whichever app
  is shown, so one added with `add_app_observer` would not hear its control while another app is.
- `trailhead_shell::settings::OpenSettings { page: Some(id) }` opens the settings at a page (Lookout's inspector opens
  its Logs page this way), or turns to it while they are open; `page: None` opens them at the page last shown.
  `CloseSettings` closes them. `SettingsShown::page()` says what is open.
- A shell with one app has no rail, and so no gear: an app with a place for one (Lookout's sidebar footer) puts a
  `tool_button(Icon::Settings, "Settings", ButtonKind::Plain)` there with `SettingsGear` on it while
  `Apps::has_rail()` is false. The shell opens the settings on a press of anything marked `SettingsGear`.
- To test a page, use `testing::windowed` with the kit's `ModalPlugin` added (`app.add_plugins(ModalPlugin)`), trigger
  `OpenSettings`, settle, and find the page's controls under the `ShownPage`; the example app's
  `the_settings_page_is_listed_under_the_app_and_its_button_resets_the_count` does this.

## 3. The `ActiveApp` state

The shell decides which app is shown, as the `ActiveApp(pub AppId)` state. It starts on the first app on the rail,
unless the `LocalStore` remembers another one from last time, and the rail sets it when a person presses an app's
button. An
app hangs everything it draws on its own value:

- **A switch is covered, and an app does nothing for it.** A press on the rail marks that app's button at once; the
  shell closes a cover over the app area (everything beside the rail, under the shell's modals, taking the pointer
  while it is up), sets `ActiveApp` once the app shown is fully covered, and opens the cover on the new app's page. How
  it covers is the person's choice in the settings (`trailhead_shell::transition`: `None`, `Fade`, `Wipe`, `Curtain`,
  `Iris`, `Switchback`, `Random`), each way about 160 ms to close and as long to open. What an app can count on: its
  `OnExit` and the next app's `OnEnter` run in the same frame, as before, once the old app's page is hidden, and the
  new page has the frame it is entered in to be laid out under the closed cover before it starts to open. What it can't: that `OnEnter` runs on the frame of the
  press, or that `ActiveApp` is the app whose button is marked during those few frames (`Switching::target()` says
  where a switch is going). Nothing an app keeps should hang on the timing; `trailhead_shell::transition::SwitchApp`
  asks for a switch as the rail does. The first app shown at startup, a desktop that asks for less motion, and `None`
  switch at once.

- **Spawn on entering, despawn on leaving.** What the app draws is spawned in `OnEnter(ActiveApp(MY_ID))` and despawned
  in `OnExit(ActiveApp(MY_ID))`. A switched-away app has no entities on screen; it is drawn again when it is switched
  back to.
- **Gate the systems.** Systems that keep the app's pages in step run with `.run_if(in_state(ActiveApp(MY_ID)))`.
- **Logic keeps running.** Teardown is of what is drawn, not of what is known: the app's resources stay, and its
  logic (in `build`) is not gated, so its state stays current while another app is shown and coming back needs no
  reload.
- **Views are a sub-state.** An app with more than one view makes them a sub-state of `ActiveApp`, so leaving the app
  leaves the view, which tears its page down with no code of the app's own. Added with `add_remembered_view`, the app
  comes back to the view it was on, after a switch to another app and after a restart:

  <!-- shown: tests/guide/views.rs#view -->
  ```rust
  use serde::{Deserialize, Serialize};
  use trailhead_shell::RememberView;

  #[derive(SubStates, Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
  #[source(ActiveApp = ActiveApp(MY_APP))]
  pub enum View {
      #[default]
      List,
      Detail,
  }

  impl ShellApp for Views {
      fn manifest(&self) -> Manifest {
          Manifest { id: MY_APP, name: "Views", icon: Icon::Kanban }
      }

      /// In `build`, so it holds headless too.
      fn build(&self, app: &mut App) {
          app.add_remembered_view::<View>(MY_APP);
      }

      fn build_ui(&self, app: &mut App) {
          app.add_systems(OnEnter(View::List), spawn_list).add_systems(OnExit(View::List), despawn_list);
      }
  }
  ```

  `add_remembered_view::<V>(app_id)` adds the sub-state (do not also call `add_sub_state`), keeps the view in the
  `LocalStore` under `trailhead_shell::view::VIEW` whenever it changes, and sets the kept one just before the
  transition that shows the app is applied, so it is the first view whose `OnEnter` runs: the default is never drawn
  on the way. One such sub-state an app. A view that needs more than its variant to draw (which project a project page
  shows) keeps that part in the `LocalStore` itself and reads it back in `build`.

  Do not restore a view by hand. Set from `OnEnter(ActiveApp(..))`, the default view has already been entered (Bevy
  creates the sub-state in the same transition, before that schedule runs) and is drawn for a frame; a `NextState`
  set before the sub-state exists is taken and dropped. Lookout's `View` (`clients/trailhead-lookout/src/board/mod.rs`)
  is a plain sub-state that starts on the board each time.
- **Gate the observers too, said once.** An observer added with Bevy's plain `add_observer` hears every event of its
  type whatever app is shown, so one app would act on another's keys and buttons. Add each one with
  `trailhead_shell::AppObservers` instead, which says which it is:

  | Method | Runs | For |
  | --- | --- | --- |
  | `add_app_observer(MY_APP, observer)` | Only while `ActiveApp` is `MY_APP` (Bevy's own run condition on the observer, a read of the state before the system runs) | What the app's pages and keys do: the kit's `Activate`, `Picked`, `ValueChange`, `TextEntered`, `InlineEdited`, a `FocusedInput<KeyboardInput>` |
  | `add_background_observer(observer)` | Whichever app is shown, as `add_observer` does | The app's logic, observing events it triggers itself (`Press`, `AddNote`), and the controls on its settings pages, which are open over any app |

  <!-- shown: tests/guide/observers.rs#observers -->
  ```rust
  use trailhead_shell::AppObservers;

  impl ShellApp for Tally {
      fn manifest(&self) -> Manifest {
          Manifest { id: MY_APP, name: "Tally", icon: Icon::Flag }
      }

      /// The logic hears its own event whichever app is shown.
      fn build(&self, app: &mut App) {
          app.init_resource::<Count>().add_background_observer(add);
      }

      /// The page's button and the app's key are heard only while the app is shown.
      fn build_ui(&self, app: &mut App) {
          app.add_app_observer(MY_APP, on_button)
              .add_app_observer(MY_APP, on_key)
              .add_systems(OnEnter(ActiveApp(MY_APP)), spawn_page)
              .add_systems(OnExit(ActiveApp(MY_APP)), despawn_page);
      }
  }

  /// Still checks the button is its own: the rail and the shell's panels are pressed while the app is shown too.
  fn on_button(activate: On<Activate>, buttons: Query<(), With<AddButton>>, mut commands: Commands) {
      if buttons.contains(activate.entity) {
          commands.trigger(Add);
      }
  }

  /// N adds one from anywhere in the app, but not while typing.
  fn on_key(key: On<FocusedInput<KeyboardInput>>, fields: Query<(), With<EditableText>>, mut commands: Commands) {
      let (pressed, from) = (&key.input, key.original_event_target());
      // The press bubbles up from what has the keyboard: act once, where it starts.
      if key.event_target() != from || fields.contains(from) || !pressed.state.is_pressed() || pressed.repeat {
          return;
      }
      if pressed.key_code == KeyCode::KeyN {
          commands.trigger(Add);
      }
  }
  ```

  The run condition says which app is shown, not whose entity was pressed: an observer of a control still checks the
  entity is its own, by a marker only the app spawns, as `on_button` does and the example app's does:

  <!-- shown: ../trailhead-app-example/src/lib.rs#on-button -->
  ```rust
  fn on_button(activate: On<Activate>, buttons: Query<(), With<PressButton>>, mut commands: Commands) {
      if buttons.contains(activate.entity) {
          commands.trigger(Press);
      }
  }
  ```

  A key has no entity of the app's to check, so for a key the gate is the whole check. Don't gate the logic: a
  `Press` triggered while another app is shown (by a test, or by another observer of the app's) must still count. The shell's
  lint (section 1) finds a bare `add_observer` in an app's sources outside its tests; an entity's own `.observe(..)`
  hears only that entity and is fine. `tests/guide/observers.rs` tests both kinds across a switch.

## 4. Where to draw

The shell hands an app no parent entity. An app's pages are roots of their own, placed beside the rail:

- **With no sidebar**, a page fills `trailhead_ui::beside_rail()` and carries `BesideRail`:
  `Node { .., ..beside_rail() }`. The example app does this.
- **With a sidebar**, the app spawns a kit `sidebar()` on entering and its pages fill `beside_sidebar()` with
  `BesideSidebar`. Lookout does this.

The kit moves the sidebar and both kinds of page over when a rail exists, and back when it does not. A shell with one
app has no rail, and the app has the whole window (`Apps::has_rail()` says which). Use `Surface::Window` for a page's own background, and give overlays
their layer from `trailhead_ui::layer` (the kit's guide, section 3). While the connection is not live the shell draws
its connect panel along the bottom, over whatever app is shown.

## 5. The `LocalStore`

`LocalStore` is a resource holding each app's own keys and values, kept in one JSON file an app
(`<shell dir>/apps/<app id>.json`) and written back by the shell after a frame in which one changed. Read in `build`,
written where the thing changes:

<!-- shown: tests/guide/store.rs#store -->
```rust
fn build(&self, app: &mut App) {
    let kept: u32 = app.world().resource::<LocalStore>().get(MY_APP, "presses").unwrap_or_default();
    app.insert_resource(Presses(kept)).add_background_observer(count_press).add_background_observer(send_draft);
}

/// Keeps the count, when it changes.
fn count_press(_: On<Press>, mut presses: ResMut<Presses>, mut store: ResMut<LocalStore>) {
    presses.0 += 1;
    store.set(MY_APP, "presses", presses.0);
}

/// A draft sent is no longer kept.
fn send_draft(_: On<SendDraft>, mut store: ResMut<LocalStore>) {
    store.remove(MY_APP, "draft");
}
```

`get<T: DeserializeOwned>(app, key) -> Option<T>` returns `None` for a key that is missing or no longer reads as a `T`.
`set<T: Serialize>(app, key, value)` writes nothing when the value is already there.

- **What it is for:** what must outlive a switch to another app or a restart of the shell: the view the app was on, a
  filter, an unsent draft, a count of the reader's own. The shell keeps the app last shown there too.
- **When it is saved:** after the frame a value changed in, and once more when the shell restarts onto a newer
  build (the update notice on the rail), so nothing kept is lost to a restart.
- **What it is not for:** the app's data. That lives on the server, as tasks or in the app data store (section 6). Losing
  this file loses nothing a person cannot put back in a moment, and a write that fails is logged and tried again on
  the next change, never worth stopping the shell for.
- **When to read and write it:** read it in `build`, into the app's resources; write it in the system or observer that
  changes the thing. Do not write it every frame: `set` compares, but there is nothing to gain.

A shell built without a directory (`ShellPlugin` without `store_in`, as in most tests) holds the values only while it
runs.

The shell keeps its own entry beside the apps' (`shell.json`): the app last shown, the text size a person picked
with Ctrl and `=`, `-` or `0` (`text_size`, in percent), which applies to every app, how the window switches apps
(`transition`, the kind's word: `fade` until another is picked), and the person's order of the apps on the rail
(`rail_order`, their ids, once one has been moved). It is read as the shell is built,
so the first frame is drawn at it. An app neither reads nor writes it: to change the size, trigger the kit's
`ChangeTextSize`, and to lay out at every size, follow the kit guide's rule on UI pixels (section 4).

## 6. Reaching the server

The connection belongs to the shell. The binary tells the shell how to connect (`Shell::connecting`,
`signing_in_with`); the shell runs the net thread, the sync and the mirror, the outbox of commands and the connect
panel, and every app shares them. Without `connecting` a shell has no connection, and the resources and state below do
not exist: an app that reads them cannot be built in such a shell. The records' types (`trailhead-model`) and the
API's calls and client (`trailhead-client`) come from the shell, as `trailhead_shell::model` and
`trailhead_shell::client`, so they are always the ones the shell was built with: an app depends on neither itself.

### The `Connection` state

`trailhead_shell::connection::Connection` is a Bevy state: `Offline` (the default: nothing dialed, refused,
unreachable, or no usable login), `Syncing` (dialed, signing in or catching up) and `Live` (signed in, the event stream
open; commands may run). `ConnectionStatus { reason: Option<Reason> }` says why it is not `Live`, in words a person can
act on (`Reason` is `Display`; `Reason::cause()` drops the wait before the next try).

Every control that sends something is disabled while not `Live`, with the reason shown: insert
`bevy::ui::InteractionDisabled` on it and show `status.reason` in a hint or a line beside it. Lookout's sidebar does
this for its New task button (`gate_new_task` in `clients/trailhead-lookout/src/sidebar.rs`) and its connection chip
(`update_chip`). Do not let a press queue work behind a greyed-out control: a `Submit` sent outside `Live` is refused
at once.

The other resources: `Api(ApiAccess { base, token, user, user_id })` once signed in (it stays after a drop; check
`Connection` before using it), `LocalEndpoint` (the shell's own endpoint id) and `Dialed` (the control plane held).

### Reading the mirrored tasks and projects

The shell keeps a mirror of the task engine's records as entities (`trailhead_shell::mirror`). Each holds its record
as its `trailhead_shell::model` type in a `Mirrored<T>` component (`Task`, `Project`, `Comment`, `Claim`, `Agent`, `User`,
`Dependency`, `Attachment`, a picture's metadata, and `Notification`), with its `TrailheadId` and its `Rev`. The sync is the only thing that changes them: a snapshot replaces
the lot, and an event replaces one entity only if it is newer. An app never writes to them.

<!-- shown: tests/guide/mirror.rs#rows -->
```rust
use trailhead_shell::mirror::{Mirrored, rows};
use trailhead_shell::model::{Project, Task};

/// What the app last read from the mirror.
#[derive(Resource, Default)]
struct Seen {
    titles: Vec<String>,
    projects: Vec<String>,
}

fn rebuild(tasks: Query<&Mirrored<Task>>, projects: Query<&Mirrored<Project>>, mut seen: ResMut<Seen>) {
    let tasks: Vec<Task> = rows(&tasks); // a clone of every task in the mirror
    seen.titles = tasks.into_iter().map(|task| task.title).collect();
    seen.projects = projects.iter().map(|project| project.0.name.clone()).collect();
}
```

`rows(&query) -> Vec<T>` clones every record of a kind. To redraw only when something changed, watch
`Changed<Mirrored<T>>` and `RemovedComponents<Mirrored<T>>`, as Lookout's `sync_rows` does
(`clients/trailhead-lookout/src/projects_page.rs`). The `Mirror` resource finds one entity by kind and id
(`mirror.entity(Kind::Task, id)`), and each change arrives first as a `trailhead_shell::sync::SyncItem` message, which
an app may read to notice an event about something it shows (`task_of(&event)` names the task an event is about).

The mirror is filled only while connected; build the view from it whatever the connection, and show the reason beside
it when not `Live`.

### A read of your own: `Fetch`

What the mirror does not hold (a task's every comment, a search) an app reads with a `trailhead_shell::net::Fetch`,
which runs on the net thread on its own task. `Fetch::new(read)` takes a closure that is given the API client
(`trailhead_shell::client::http::Client`) while the link is `Live` and `None` otherwise, and returns a future of the app's own
`Message`. The answer is written into the world as that message. A read has no retry or idempotency key of its own, so
tag the message (with a sequence number) to tell a current answer from a stale one. Modelled on
`clients/trailhead-lookout/src/detail.rs`:

<!-- shown: tests/guide/fetch.rs#fetch -->
```rust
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
```

In `build`:

<!-- shown: tests/guide/fetch.rs#build -->
```rust
fn build(&self, app: &mut App) {
    app.add_message::<DetailReply>()
        .init_resource::<Shown>()
        .add_background_observer(ask)
        .add_systems(Update, take_replies);
}
```

Ask only while `Live`, and ask again on `OnEnter(Connection::Live)` for what was in flight when the link dropped,
since it will not be answered (detail.rs's `DetailPlugin` does both).

The client reads bytes as well as JSON: `api.attachment_bytes(id)` returns a picture's PNG, which comes through the
tunnel intact (`tests/connection.rs` reads a 2 MiB one). Read only what is shown, a few at a time, and keep what was
read by its hash: Lookout's `clients/trailhead-lookout/src/pictures.rs` does, and decodes with the kit's `png_image`.

### A write: the commands

Every write is a command: one REST request, with `If-Match` and an `Idempotency-Key`, through the shell's outbox
(`trailhead_shell::commands`).

- **Send** a `Submit { source: Entity, request: Request }` message. `source` is the control the answer goes back to
  (the button, the inline field). `Request::new(call, if_match)` takes a `trailhead_shell::client::http::Call` (the endpoint
  and its typed body, such as `Call::UpdateTask { key, update }`) and the version the control saw, and makes a fresh
  idempotency key that every retry of this command carries.
- **Check** what a test sent with `request.method()`, the shell's `trailhead_shell::commands::Method` (`Get`, `Post`,
  `Put`, `Patch`, `Delete`; `Method::of(&call)` for a bare `Call`), and `request.call.path()`: an app may not name the
  HTTP client, whose method type `Call::method` returns.
- **Read** `CommandDone { source, id, outcome }` messages and take those whose `source` is yours. `Outcome` is
  `Ok { version }`, `Conflict { current_version, message }` (the version the control saw is stale), `Forbidden(..)`,
  `RateLimited { retry_after, message }` or `Failed(..)` (anything else, with the server's words: a `409` such as
  `invalid_transition` is a refusal, not a stale version, so it is `Failed`).
- **Do not apply a write locally.** A successful write comes back through the event stream into the mirror, and the
  view follows the mirror. On `Ok`, close the form or confirm the inline edit; on anything else, show why beside the
  control and keep what the person typed.

The outbox sends only while `Live`. A command in flight when the link drops is sent again with the same key once
`Live` returns, so a retry the server already applied gets that answer back instead of running twice; a rate-limited
one is retried after its `Retry-After`; after `MAX_ATTEMPTS` failures it is reported `Failed`. When the connection
comes back on another server, or signed in as someone else, what was waiting is reported `Failed` too, never sent
there, and the record mirror starts empty (TRAIL-1770). A command never silently disappears.

Modelled on `clients/trailhead-lookout/src/inspector/edit.rs` and `author.rs`:

<!-- shown: tests/guide/title.rs#submit -->
```rust
use trailhead_shell::client::http::{Call, TaskUpdate};
use trailhead_shell::commands::{CommandDone, Outcome, Request, Submit};
use trailhead_shell::model::TaskKey;
use trailhead_ui::{InlineEdited, InlineText};

/// On an `inline_text` showing a task's title: the task, the version shown, and the title before the edit in flight.
#[derive(Component)]
struct TitleOf {
    key: String,
    version: i64,
    old: String,
}

fn on_inline_edited(edited: On<InlineEdited>, mut mine: Query<&mut TitleOf>, mut submit: MessageWriter<Submit>) {
    let Ok(mut title) = mine.get_mut(edited.entity) else { return };
    title.old = edited.old.clone();
    let update = TaskUpdate { title: Some(edited.new.trim().to_string()), ..Default::default() };
    let request = Request::new(Call::UpdateTask { key: TaskKey(title.key.clone()), update }, Some(title.version));
    submit.write(Submit { source: edited.entity, request });
}

fn finish(mut done: MessageReader<CommandDone>, mut texts: Query<(&mut InlineText, &TitleOf)>) {
    for d in done.read() {
        let Ok((mut text, title)) = texts.get_mut(d.source) else { continue };
        match &d.outcome {
            Outcome::Ok { .. } => text.confirm(),
            other => text.fail(title.old.clone(), describe(other)),
        }
    }
}

/// An outcome in words a person can act on.
fn describe(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Ok { .. } => String::new(),
        Outcome::Conflict { message, .. } => format!("It changed since you opened it ({message})."),
        Outcome::Forbidden(message) => format!("Not allowed: {message}"),
        Outcome::RateLimited { message, .. } => format!("Slow down ({message})."),
        Outcome::Failed(message) => message.clone(),
    }
}
```

`TitleOf` is the app's own component; the observer goes in `build_ui` beside the inline text, and `finish` in `build`.
Lookout's fuller `describe` is in `author.rs`. Lookout keeps the edit in flight in a `Pending` on the control, which
also lets it refuse a second edit while the first is unanswered.

### Notifications

The server keeps what a person is told (`docs/app-platform.md`, "Notifications"); the shell mirrors them as
`Mirrored<Notification>` and shows them: the bell at the rail's foot with the count of unread ones, its panel, and on
each app's button the count of the unread ones whose `source` is that app's id. An app draws none of it. What it can do
(`trailhead_shell::notifications`):

- **Hear one arrive.** `NotificationArrived(Notification)` is a message written when a notification arrives raised and
  unread off the event stream while the shell runs, and wasn't held before: never for one loaded with a snapshot, at
  launch or after a long disconnect, and never for a change to one (read, unread, resolved). Read it with a
  `MessageReader` to do something of your own. It is written whatever the person's settings say; what the shell does
  about it is theirs (below).
- **Mark the ones about a task read** when the person opens the task: `commands.trigger(ReadNotificationsAbout {
  task_id })` sends a read for each unread one about it. Lookout does this when its task modal opens a task
  (`clients/trailhead-lookout/src/detail.rs`).
- **Mark one read or unread yourself** with a command, `Call::ReadNotification(id)`, `Call::UnreadNotification(id)` or
  `Call::ReadAllNotifications`; the stream brings the change back to the mirror, as for any write.
- **Open the panel**: `commands.trigger(OpenNotifications)`.
- **Hold a bell of your own** in a shell with one app, which has no rail: put a
  `tool_button(Icon::Bell, BELL_HINT, ButtonKind::Plain)` with `NotificationBell` on it where the app keeps such
  things (Lookout's sidebar footer, beside the gear) while `Apps::has_rail()` is false. The shell puts the count on it,
  rings it and opens the panel when it is pressed.
- `NotificationCounts { shown }` is whether the counts are shown, the bell's and the apps', and follows the person's
  setting; `source_label` names a source as the panel does (an app's icon and name, Trailhead for `server`, Factory
  for `factory`).

**The person's settings** (`trailhead_shell::notification_settings`) decide what the shell does with each one. They are
kept on the server and held in `NotificationPrefs { settings, answered, error }`, read when the connection goes live,
every minute while it is, after a save and when the Notifications page opens; until the server has said them, the
defaults hold (every source interrupts, the sound and the counts on). An arrival does what
`settings.alert(source, now, minute of the day)` says, with the time and zone from the `Clock` resource (the
machine's own; a test inserts `Clock::new(..)` to set it):

| Alert | What the shell does |
| --- | --- |
| `None` (a silent source) | Listed in the panel only, and left out of every count, the bell's and the rail's. |
| `Count` (quiet hours or focus) | Counted; no ring, no sound, no desktop notification. Held for the notice at their end. |
| `Ring` (a bell source) | The bell rings (`RingBells`), with the sound if `settings.sound`; never the desktop. |
| `Interrupt` | With window focus, the bell rings with the sound; without it, the desktop shows it, with its theme's sound if `settings.sound`. |

When quiet hours or focus end, what arrived meanwhile and is still unread is said once: one ring with focus, one
desktop notification ("3 things need you") for those from interrupting sources without. The sound inside the window
is the desktop theme's own message sound, played by the desktop (`canberra-gtk-play`, through the `Sound` resource
`Shell::run` inserts); the shell ships none. The person sets all of it on the Notifications page among the shell's own
settings, and focus from the bell's panel; each saves the settings last read with only that part changed
(`SaveNotificationSettings`, a `PUT` command). An app reads `NotificationPrefs` if it wants to, and changes nothing
of it.

The desktop's own notifications are the shell's too (`trailhead_shell::desktop`): one that arrives while the window
has no focus is shown there, with its link buttons, and taken down once it is read or resolved; several arriving
together are one. An app does nothing for it. A test that wants to see what would be shown inserts a `Desktop` holding
its own `DesktopLink`, as `src/desktop.rs`'s tests do; without one a shell shows nothing there. The same goes for
the sound: a `Sound` holding a `Speaker` of the test's own, as `src/notification_settings.rs`'s tests do.

**Raising one of your own.** Trigger `Notify` from the app's code, and the shell sends it to the server as a command:

<!-- shown: tests/guide/notify.rs#notify -->
```rust
use trailhead_shell::notifications::{Notify, ResolveNotifications};

fn tell_due(_: On<DueToday>, mut commands: Commands) {
    commands.trigger(
        Notify::new(MY_APP, "ticklist.due", "Three are due today")
            .body("Pay the rent, call the vet, water the plants.")
            .subject("due-today")
            .link("Open the list", "https://example.com/list"),
    );
}

/// Later, when the thing no longer needs the person, wherever they dealt with it.
fn dealt_with(_: On<AllDone>, mut commands: Commands) {
    commands.trigger(ResolveNotifications { source: MY_APP, subject: "due-today".into() });
}
```

- `source` is the app's own id: the panel names the app on it and the rail counts it on the app's button, and the
  person's level for the app decides whether it rings or interrupts. `kind` is a short name of the sort of thing it is
  (`<app>.<what>`). `.task(key)` ties it to a task, which resolves it when the task is finished.
- It comes back on the event stream like any other, so do not show it yourself, and nothing is answered to the app.
- Only while the connection is `Live`: raised otherwise it is dropped (the log says so). An app cannot raise one while
  the window is closed.
- The example app raises one every tenth press and resolves it when the count is reset (`count_press`,
  `reset_count`); its test `every_tenth_press_raises_a_notification_and_a_reset_resolves_it` checks what is sent.

To test them, give a snapshot notifications (`fixture::notification_json`) or feed an event with `"entity":
"notification"` and a kind of `notification.raised`, as `src/notifications.rs`'s tests do.

### An app's own data: the record mirror

What an app keeps that isn't a task (a snooze, a bookmark, a pull request a connector brings) lives in the server's
app data store, one SQLite file per app (`docs/app-platform.md`, "The app data store and connectors"). The rule for
which is which: **something done elsewhere is a record, not a task.** A pull request or a Jira ticket is finished in
GitHub or Jira, so it is a record an app shows; a task is what gets done in Trailhead, with its status, claims and
ready queue. Something kept (a contact, a note) is a record too.

**Declaring.** The shape of the data is declared in a file, `apps/<id>/collections.toml` in the apps repo, beside the
app's `Cargo.toml`, not in its Rust: the server checks every write against it and a connector has to know it, and
neither links the app. The server registers it from the checkout its builder last built, so a shape goes live with the
window that uses it.

<!-- shown: tests/collections.toml -->
```toml
[collections.snoozes]
fields = { item = "string", until = "timestamp?" }

[collections.pull_requests]
from = "github.pull_requests"
```

A field is `string`, `integer`, `number`, `boolean`, `timestamp` (RFC 3339), `day` (`YYYY-MM-DD`), `url` or `json`,
`[]` after it for a list, then `?` for optional. A shape changes by addition only (a new collection, a new optional
field); anything else is a new collection. A collection with `from = "<connector>.<feed>"` is filled from a
connector's feed and is read-only to the app. Adding or changing this file is a grade 3 change.

The Rust side names the collections the app reads and the type each record's data deserializes into, with serde:

<!-- shown: tests/guide/records.rs#collections -->
```rust
use serde::{Deserialize, Serialize};
use trailhead_shell::records::Collections;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Snooze {
    pub item: String,
    pub until: Option<jiff::Timestamp>,
}
```

and in `impl ShellApp`:

<!-- shown: tests/guide/records.rs#collections-fn -->
```rust
fn collections(&self) -> Collections {
    Collections::declared(include_str!("../collections.toml")).keep::<Snooze>("snoozes")
}
```

`Collections::declared` panics on a file that doesn't parse and `keep` on a collection the file doesn't declare (or
one kept twice), so any test that builds the app catches a typo. A connected shell then mirrors each kept collection
while it is live: a snapshot read page by page, then the app's own event stream, with a cursor per app, resumed after
a drop as the tasks' stream is. An app the server has no declaration for yet, or that the token doesn't reach, is not
an error: the shell says so once in its log and asks again about once a minute.

**Reading.** Each record is an entity holding a `trailhead_shell::records::Record<T>`, read with an ordinary query:

<!-- shown: tests/guide/records.rs#rows -->
```rust
use trailhead_shell::records::{Record, RecordMirror};

/// What the app last read: whether the snoozes have loaded, and each one's id, key, version and item.
#[derive(Resource, Default)]
struct Snoozed {
    loaded: bool,
    rows: Vec<(uuid::Uuid, Option<String>, i64, String)>,
}

fn rows(snoozes: Query<&Record<Snooze>>, mirror: Option<Res<RecordMirror>>, mut snoozed: ResMut<Snoozed>) {
    snoozed.loaded = mirror.is_some_and(|m| m.loaded(MY_APP, "snoozes"));
    snoozed.rows = snoozes.iter().map(|s| (s.id, s.key.clone(), s.version, s.data.item.clone())).collect();
}
```

- `Record<T>` has `app`, `collection`, `id` (a UUID), `key` (the name something outside gave it, unique in its
  collection), `version`, `created_at`, `updated_at` and `data: T`. The entity also has a `RecordOf { app,
  collection, id }`. Filter on `collection` when one type is kept in two collections.
- The mirror is the only thing that changes them: a snapshot replaces everything held of the app, an event replaces
  one record in place only if its version is newer, and a removal despawns it. Watch `Changed<Record<T>>` (or
  `Ref<Record<T>>::is_changed`) and `RemovedComponents<Record<T>>` to redraw only what changed, and keep rows with the
  kit's `Keyed` by record id, as the example app does.
- **"Empty" or "not yet".** `RecordMirror::loaded(app, collection)` is true once the collection has been read at
  least once, and stays true through a drop of the connection. Before it, no records means "not loaded yet"; after
  it, "none". `RecordMirror::status(app)` says where the app's sync is (`Loading`, `Live`, `Reconnecting`,
  `NotRegistered`, `Forbidden`), and `feed(app, collection)` names the feed a collection is filled from.
- A record whose data doesn't deserialize into `T` (a field the app's type doesn't expect, say) is left out, said once
  in the log, and an older copy that did read stays. It never panics. Keep `T` in step with the file: an optional
  field is an `Option`.
- `RecordMirror` exists only in a shell with a connection (or a test's), so take it as `Option<Res<RecordMirror>>`.

**Writing.** Every write is a command through the outbox, as a task write is (above, "A write: the commands"):
`trailhead_shell::records` makes the `Request` to send in a `Submit`.

| Write | Request | If-Match |
| --- | --- | --- |
| Create | `records::create(MY_APP, "snoozes", &snooze)` | none |
| Create with a key (a taken key is refused) | `records::create_keyed(MY_APP, "snoozes", key, &snooze)` | none |
| Write by key: make the record with this key look like this, creating it if there is none | `records::put(MY_APP, "snoozes", key, &snooze)` | none |
| Change (a JSON merge patch of the fields: `null` removes an optional one) | `record.change(json!({"until": null}))` | the record's version |
| Replace the fields, whole (the key stays) | `record.replace(&snooze)` | the record's version |
| Remove | `record.delete()` | the record's version |

The answer is a `CommandDone` for the `source`, as for a task: `Ok`, `Conflict` when the record changed since the
version the control saw, `Forbidden`, or `Failed` with the server's words (a field missing, unknown or of the wrong
type is named). Do not apply a write locally: the result comes back through the stream into the mirror. A write to a
collection filled from a feed is refused at once by the shell, as `Forbidden`, without going to the server, so offer
no control that writes to one. Several writes as one transaction is `Call::AppBatch` in a `Request::new`, and undo
is `Call::UndoApp`.

**Testing.** Under `test-support`, with no server:

- `trailhead_shell::fixture::record_json(json!({"id": "n1", "data": {..}, "version": 2}))` makes a whole record from
  the fields a test cares about (short names stand in for ids, as for tasks: `fixture::id("n1")`), and
  `fixture::app_event(json!({"id": 1, "collection": .., "record_id": "n1", "before": .., "after": ..}))` an event off
  an app's stream (a removal has `before` and no `after`).
- `testing::fill_records(&mut app, MY_APP, vec![("snoozes", vec![record_json(..)])])` replaces what the mirror holds
  of the app, marks those collections loaded, and settles; `testing::feed_record(&mut app, MY_APP, app_event(..))`
  hands it one event (its `id` above the last one fed).
- Writes are checked with `sent` and answered with `answer`, as for tasks.

Under `test-server`, against a real server: `Server::declare_app(&MyApp)` registers the app's `collections.toml`
(`PUT /v1/apps/{app}/declaration`, as the builder would), `Server::client()` writes as someone else would,
`testing::server::live(&server, ShellPlugin::new().with(MyApp))` builds a headless shell connected to it and runs it
until live, and `testing::server::records_caught_up(&mut shell, &server, MY_APP)` runs it until every kept
collection has loaded and the app's newest event is applied. None of it names the network, so the app's lint stays
clean. The example app's `tests/notes.rs` is the one to copy.

### Work of your own on the net thread: `LinkJob`

A `LinkJob` is work an app runs on the net thread for as long as a control plane is held, such as a stream of its own
over `trailhead/ui/0`. `start(&mut self, link: HeldLink)` is called on the net thread's runtime each time a control
plane is dialed and returns the future to spawn; that task is aborted when the control plane is replaced or let go
(`released(&mut self)` is called then) and when the net thread ends. A job reports over the app's own channel, not
through the shell: the app makes the channel, gives the sending end to the job from `ShellApp::link_jobs`, and adds
the receiving end as a resource in `build` (Lookout's `factory_link()` in
`clients/trailhead-lookout/src/factory_link.rs` returns both halves). Lookout's factory status and log streams are the
only jobs today. An app that only reads the API uses `Fetch`, not a job.

## 7. Testing an app

An app carries four kinds of test, and the example app has one of each, plus a live test of its own data. The helpers are the shell's, in
`trailhead_shell::testing`, behind its `test-support` feature: turn it on for `trailhead-shell` in
`[dev-dependencies]`. It pulls in nothing the shell does not already.

- **Logic, headless.** `testing::headless(ShellPlugin::new().with(MyApp).with(Other))` builds a Bevy app with
  `MinimalPlugins`, `StatesPlugin` and the shell (add `.store_in(dir)` with a temporary directory to test what
  outlives a restart), and settles it. It runs `build` only: no window, no kit plugins. Drive it by triggering the
  app's events and with `show(&mut app, id)`, which switches apps at once, without the cover a press on the rail
  draws (it ends any switch under way first), so the app is shown when it returns; `Other` (id `OTHER`) is an app that
  does nothing, standing in for "another app is shown". A press on the rail in a test (`Activate` on its `OpenApp`
  button) goes through the cover, which runs on real time: set `AppTransition(TransitionKind::None)` first, or step
  the frames with `bevy::time::TimeUpdateStrategy::ManualDuration`.
- **Drawing, in a windowed test app.** `testing::windowed(shell)` is the same with the shell windowed, which also runs
  `build_ui` and the rail, with the assets scenes need. The kit's `UiPlugin` and `ThemePlugin` are not added, so this
  checks what is spawned and kept, not how it looks. `settle(&mut app)` runs the few frames a change takes to land.
- **The lint**, over `src`, `tests` and `Cargo.toml` (section 1), and the kit's `redraws` scan over `src`.
- **Shots**, which draw the app's views to PNGs: below, under "Showing how it looks".

Both test apps carry the shell's connection without its net thread (`TestConnection`): the `Connection` state
(`Offline` until a test sets it with `set_connection(&mut app, Connection::Live)`), `ConnectionStatus`, the mirror and
the outbox. So a test of an app that uses the connection needs no server, and neither does a test of a binary's
whole shell: one holding Lookout, which can't be built in a shell with no connection, builds in `headless` with no
`NetConfig` (`clients/trailhead-desktop/src/main.rs`'s test does it). Don't give a test shell `connecting` with a
`NetConfig` of its own making: that starts the real net thread, which a test of what is held doesn't want.

- `trailhead_shell::fixture` makes whole model values and their JSON from the few fields a test cares about (`task`,
  `task_json`, `project`, `comment`, `claim`, `agent`, `user`, `sync_event`, `at`). Short names stand in for ids
  (`"t7"`), each turned into a stable UUID by `id`/`sid`.
- `fill(&mut app, Snapshot { at: 1, projects, tasks, ..default() })` replaces the mirror with those records, as a sync
  would; `feed(&mut app, sync_event(json!({..})))` hands it one event off the stream.
- `sent(&mut app) -> Vec<Submit>` takes what the app sent since the last look, and
  `answer(&mut app, source, Outcome::..)` is the server's answer to the command sent from `source`.
- `one::<Marker>(&mut app)` is the one entity holding one of the app's markers (and fails unless there is exactly
  one), `all_with::<Marker>` is every one in order, and `entities(&mut app)` is every entity in the world in order:
  the same list before and after a change shows it was made in place.

<!-- shown: tests/guide/title.rs#test -->
```rust
use trailhead_shell::commands::{Method, Outcome};
use trailhead_shell::connection::Connection;
use trailhead_shell::fixture::{project_json, task_json};
use trailhead_shell::sync::Snapshot;
use trailhead_shell::testing::{Other, answer, fill, sent, set_connection, windowed};

let mut app = windowed(ShellPlugin::new().with(Titles).with(Other));
set_connection(&mut app, Connection::Live);
let projects = vec![project_json(json!({"id": "p1", "key": "HOME"}))];
let tasks = vec![task_json(json!({"id": "t1", "key": "HOME-1", "title": "Water plants"}))];
fill(&mut app, Snapshot { at: 1, projects, tasks, ..default() });
// A person renames the task where its title is shown.
let title = spawn_title(&mut app);
let (old, new) = ("Water plants".to_string(), "Water the plants".to_string());
app.world_mut().trigger(InlineEdited { entity: title, old, new });
let out = sent(&mut app);
assert_eq!((out[0].request.method(), out[0].request.call.path().as_str()), (Method::Patch, "/v1/tasks/HOME-1"));
answer(&mut app, out[0].source, Outcome::Failed("try later".into()));
```

The shell's `test-server` feature (which turns on `test-support`) adds `trailhead_shell::testing::server`: an
in-process Trailhead server behind a local iroh endpoint (`Server::new().await`, `Server::config` for the shell's
`NetConfig`, `endpoint`, `allowed_and_live`), to go live against with a shell told to connect, driven with
`testing::until`, `send`, `state` and `reason`; `live`, `Server::declare_app` and `records_caught_up` do it for an
app's own data with nothing of the network named in the test (section 6, "An app's own data"). It brings the task
engine, the server and axum into the lockfile, so only a test of work over the real connection wants it: Lookout's
`tests/factory_link.rs`, the shell's own `tests/connection.rs` and `tests/records.rs`, and the example app's
`tests/notes.rs`.

Two traps in these tests:

- **A marker inserted after `queue_spawn_scene` is added before the scene's components.** The scene is spawned
  later, so on the frame a system first sees `Ref<Marker>::is_added()`, the widget's own components (its `Text`,
  `Notice`, `NavItem`) are not there yet, and the frame they arrive `Marker` is no longer added; a component of the
  scene's own type inserted beside it is overwritten. Spawn with `commands.spawn_scene` instead, which puts the scene
  down when the command runs, so what is inserted after lands after it; or give the widget what it should show when
  spawning it (`notice_with`, the text's own words); or watch what the scene gives (`Ref<Text>::is_added()`), never
  the marker. The kit's guide, section 4, has the rule.
- **An event triggered from an observer lands on the next flush.** An observer that triggers an event of the app's own
  (`commands.trigger(AddItem(..))` from an `Activate` or the kit's `TextEntered`) queues it; a test that triggers the
  press with `world.trigger(..)` and reads what it caused at once must call `app.world_mut().flush()` first (or
  `settle`).

What the example app's tests cover, and why each matters:

- `pressing_adds_to_the_count_and_it_is_kept_for_the_next_shell`: the logic runs with no window, and what is kept in
  the `LocalStore` is there for a second shell built on the same directory.
- `switching_away_despawns_the_page_and_switching_back_shows_the_kept_count`: the page exists only while the app is
  shown, and the app's logic keeps running while it is not (a press while another app is shown still counts).
- `every_tenth_press_raises_a_notification_and_a_reset_resolves_it`: what the app raises and resolves is sent as
  commands, checked with `sent`, without a server.
- `the_settings_page_is_listed_under_the_app_and_its_button_resets_the_count`: the app's page is in the shell's
  settings under its name, filled when shown, and what its control does is kept.
- `the_pages_button_is_heard_only_while_the_app_is_shown`: the page's button's observer, added with
  `add_app_observer`, does nothing while another app is shown and hears it again once the app is.
- `pressing_the_button_changes_the_count_line_and_nothing_else_is_respawned`: a change is made in place. The count
  line keeps its entity and `entities` is the same before and after, which is the kit's rule that a surface
  is spawned once and updated in place. `tests/design_system.rs` runs the kit's `redraws` scan for the same rule.
- `notes::tests::an_add_and_a_remove_are_sent_as_commands_and_a_refusal_is_kept_to_show`: an app's writes to its own
  data, from fixtures (`fill_records`), checked with `sent` and answered with `answer`.
- `notes::tests::a_note_changed_added_or_removed_elsewhere_is_shown_in_place`: records arriving by the stream
  (`feed_record`) change the rows in place, by key.
- `tests/notes.rs`: the notes against an in-process server (`testing::server::live`), declared, loaded, added to and
  removed from.

### Showing how it looks: the shots test

The other tests check what is spawned, not how it looks. `tests/shots.rs` draws the app's views to PNGs, with no
window, display or GPU, so a person or a reviewing agent can see a change. The helper is
`trailhead_shell::testing::shot`, behind the shell's `shots` feature (which turns on `test-support` and pulls in nothing
else); the example app's `tests/shots.rs` is the one to copy.

1. In `[dev-dependencies]`, turn on `shots`: `trailhead-shell = { workspace = true, features = ["test-support", "shots"] }`.
2. Write one ``#[test] #[ignore = "needs a render adapter: run with `mise run shots`"] fn shots()``. Build the shell with
   `shot(ShellPlugin::new().with(MyApp).with(Other), ShotOptions { size: (w, h), ..ShotOptions::default() })` (the
   default is 1280×800 at scale 1.0, dark). It is the shell as `Shell` runs it, with Bevy's renderer drawing into an
   image: the kit's theme worn `ThemePlugin::fixed` (the desktop is never asked), `UiPlugin`, the apps windowed and the
   test connection. `shot_with(shell, options, plugins)` adds plugins of the test's own before it starts.
3. Set each view up from fixtures, as in the other tests: the `ShotApp` derefs to the `App`, so `fill`, `feed`,
   `show`, `set_connection`, `settle`, `world_mut().trigger(Activate { entity })` and setting a resource all work on
   it. Nothing comes from a server or the machine.
4. Take `shot.picture()`, assert it is the size asked for (`picture.size() == shot.options().pixels()`) and holds more
   than a handful of colors (`picture.colors() > 16`, so a blank frame fails), and `picture.save(name)`. The name is
   `<app>-<view>-<theme>` (`example-page-dark`, `lookout-board-light`), with the text size after the view when it isn't
   100% (`lookout-board-150-dark`): `shot.options().name("lookout", "board")` makes it. It is written to `SHOTS_DIR`,
   or `shots` in the target directory.
5. Change the view, or `set_theme(ShotTheme::Light)`, `set_size((w, h))`, `set_text_size(TextSize::nearest(150))` or
   `set_options(..)`, and take the next. Pick a size per view that shows all of it: a board wide enough for its
   columns, a page tall enough for its form. `ShotOptions::text_size` is how big the UI is drawn, as a person sets it
   with Ctrl and `=`; `scale` is the screen's own, which makes the picture larger instead. Take an app's busiest views
   at 150% too, and look at each beside its 100% twin: everything larger, nothing cut off, overlapping or left at the
   old size.

Each view is named, and set up from fixtures, so the same name shows the same thing before and after a change. A
picture is the same byte for byte from run to run on one renderer (time steps by a fixed amount a frame, and the
theme, size and scale are fixed), but a GPU and software rendering differ by a level or two a channel, so a before and
an after to compare must come from the same one. Text an app works out from the clock (`3d ago`) or the machine's time
zone changes with them; `mise run shots` sets `TZ=UTC`.

`mise run shots` runs every crate's shots, one cargo invocation, and says where the PNGs went. They need a render
adapter: a GPU, or Mesa's lavapipe in software with `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json` (slower,
and with no display, no Wayland, X11 or D-Bus, needed). CI does not run them yet: it has no adapter.

## 8. The example app, file by file

`clients/trailhead-app-example` is the reference a new app is copied from. Copy the crate, rename it, and change the
parts below.

- **`Cargo.toml`.** Depends on `bevy` as `bevy.workspace = true`, naming no features of its own: the workspace's
  Bevy is the shell's (this repo's root `Cargo.toml` lists its features, and an apps repo's root lists the same), so
  every crate compiles one Bevy, built alone or together, and a copy is right in an apps repo as it is. Then on
  `trailhead-shell` and on `trailhead-ui`, and on `serde` and `uuid` for its notes' records; for
  tests, `trailhead-shell` with `test-support`, `test-server` (the live test of the notes) and `shots`, `tempfile`,
  `tokio` and `serde_json`. Not `trailhead-model` or `trailhead-client`: an app that reads the mirror or writes takes
  them from the shell (`trailhead_shell::model`, `trailhead_shell::client`), so they can't be at another revision
  than the shell's. No feathers, and nothing that reaches the file system, the network or other processes.
- **`collections.toml`.** The app's collections in the app data store: `notes`, each with a `text`. In an apps repo it
  is `apps/<id>/collections.toml`, which the server registers itself; this one is registered by the app's tests.
- **`src/lib.rs`**, in order:
  - The id, `EXAMPLE: AppId = AppId("example")`, and the `LocalStore` key `PRESSES`.
  - `Example`, the type given to the shell.
  - `COUNT_SETTINGS`, the `PageId` of its page in the shell's settings.
  - The logic's state and events: `Presses` (a resource), `Press` and `ResetCount` (events any caller can trigger).
    `count_press` raises a notification every `MILESTONE` presses and `reset_count` resolves it (section 6,
    "Notifications").
  - The markers: `ExamplePage` (the page's root, present only while the app is shown), `CountLine`, `PressButton`,
    `ResetButton` (on its settings page).
  - `impl ShellApp for Example`: `manifest` names it with `Icon::Flag`; `build` reads the kept count from the
    `LocalStore` and adds the observers that count a press and reset the count, keeping it, with
    `add_background_observer`; `build_ui` adds the observer of the page's button with `add_app_observer` and that of
    the settings page's with `add_background_observer`, `spawn_page` on `OnEnter(ActiveApp(EXAMPLE))`, `despawn_page` on `OnExit`, and
    `show_count` gated on the app being shown; `settings_pages` gives its one page, Count, which `count_settings`
    fills with a setting holding the Reset button; `collections` keeps `notes` as `Note`s. It has no `paint` and no
    `link_jobs`. `build` adds the notes' logic (`NotesPlugin`) and `build_ui` their drawing (`NotesUiPlugin`).
  - `spawn_page` builds one page: a root filling `beside_rail()` with `BesideRail` and `Surface::Window`, a title, a
    dim line, the count line and a button, each a kit scene spawned under it with `ChildOf`.
  - `show_count` sets the count line's text in place with `set_text` when `Presses` changes.
  - The tests (section 7), on the shell's `testing` helpers.
- **`src/notes.rs`**: the notes, an app's own data (section 6, "An app's own data"). `Note` is a record's data;
  `AddNote` and `RemoveNote` are the events the page triggers, which `NotesPlugin` turns into commands
  (`records::create`, `Record::delete`), keeping what the server said of the last one in `NotesProblem`.
  `NotesUiPlugin` keeps the rows in step with the mirror by key with the kit's `Keyed` (`sync_rows`, only when a note
  changed), the line over them saying "Not loaded yet", "No notes yet" or how many, the notice saying a refusal, and
  Add and each row's remove button disabled while the connection isn't live. `spawn_notes` spawns the section under
  the page.
- **`tests/design_system.rs`**: the lint over the app's sources, with an empty allowlist, and the kit's `redraws`
  scan with an empty one.
- **`tests/notes.rs`**: the notes live against an in-process server.

## 9. Adding an app to a shell

A shell is assembled by a binary, in a few lines. `clients/trailhead-desktop/src/main.rs` is the one in this repo:

<!-- shown: ../trailhead-desktop/src/main.rs#main -->
```rust
fn main() {
    Shell::from_env().with(Lookout::from_env()).run();
}
```

`Shell::from_env()` is the shell as a binary runs it: it dials the control plane whose endpoint id is the binary's
first argument (or the one dialed last time), signs in with `TRAILHEAD_SHELL_TOKEN` (`trailhead_shell::TOKEN_ENV`)
when it is set, and keeps what the window remembers where `NetConfig::from_env` says. An app that reads settings of
its own from the environment offers its own constructor, as Lookout's `from_env` reads `LOOKOUT_QUEUE`. A binary that
needs something else builds the same from `Shell::new(dir)`, `connecting` and `signing_in_with`.

Adding an app is one more `.with(MyApp)`, after the ones already given: the rail shows the apps in that order until a
person drags one to another place (or moves it with Alt and Up or Down), and the first is shown at the first start.
The person's order is kept (`rail_order` in `shell.json`) and applied over the binary's at the next start: an app no
longer given drops out of it, and a new one goes at the end, in the order given. Everything that follows the rail
follows it too: which way a switch's cover travels, the apps' settings pages, the About page's list.
`trailhead_shell::MoveApp { app, to }` moves an app as a drag does, and `Apps` is always in the rail's order. The
rail's foot (Ask, the update notice, the failed build, the bell, the gear) is not part of the list. `Shell::new(dir)` keeps what the window remembers on this machine under `dir` (the
theme picked, in `theme`, and each app's `LocalStore`, under `apps/`); `NetConfig::from_env` puts that under `shell` in
Trailhead's config directory, or `TRAILHEAD_SHELL_DIR`. `Shell::run` opens the window (titled Trailhead, with the app
id `trailhead` and its icon), adds Bevy's default plugins, the kit's `ThemePlugin` with every app's `paint` applied and
its `UiPlugin`, then the `ShellPlugin` with the apps, and runs until the window is closed. In the apps repo, its
`shell/` crate is the same binary with that repo's apps, which the server's builder builds after each merge and
`trailhead app` runs. Started that way (`TRAILHEAD_SHELL_BUILD` names the build), the shell shows an update notice at
the foot of the rail when a newer build is ready. Pressing it opens a panel listing the commits the newer build brings,
whose Restart ends `Shell::run` with the restart code the launcher answers; a binary needs nothing of its own for this,
as long as it ends by calling `Shell::run`. Under the update notice, while the server's newest commit failed to build
(from the failure until a build succeeds, through its retries), the rail shows a warning in the danger color whose hint
names the commit and when it is tried again; pressing it opens the settings on the Server page, which shows the
failure's message and the end of cargo's output.

A binary that names its apps twice, to the shell it runs and to a test that builds that shell headless, keeps them in
one list instead. A boxed app is an app (`impl ShellApp for Box<A>`), so the list is a `Vec<Box<dyn ShellApp>>`:

<!-- shown: tests/guide/apps.rs#list -->
```rust
/// Every app this binary holds, in the order the rail shows them.
pub fn apps() -> Vec<Box<dyn ShellApp>> {
    vec![Box::new(Named(AppId("notes"))), Box::new(Named(AppId("maps")))]
}
```

and each takes it in turn with `fold`, the binary onto its `Shell` (`apps().into_iter().fold(shell, Shell::with)`) and
the test onto a `ShellPlugin`:

<!-- shown: tests/guide/apps.rs#test -->
```rust
let shell = headless(apps().into_iter().fold(ShellPlugin::new(), ShellPlugin::with));
let held: Vec<AppId> = shell.world().resource::<Apps>().iter().map(|m| m.id).collect();
assert_eq!(held, apps().iter().map(|a| a.manifest().id).collect::<Vec<_>>());
```

While the connection is live and the server has an apps repo (`[shell] repo`), the foot of the rail also holds an Ask
button, above the update notice; under them is the bell (section 6, "Notifications"), in any shell with a connection,
and under it all the gear that opens the settings (section 2, "Settings pages"). Ask opens a form for asking for a change to one of the apps the server's factory
builds (the projects pointed at the apps repo) or for a new app, which the server turns into a graded task, or a new
project and its first task (`docs/app-platform.md`, "Asking for an app"). Nothing of it is an app's: a shell with one
app has no rail, and so no Ask, no update notice and no failed build, and its bell and gear are the app's to place.

## 10. Views

Everything about building an app's views (the widgets, colors, sizes, spacing, icons, layers, in-place updates,
scrolling, the rules that came from real bugs, recipes and the design-system lint) is in the kit's guide,
`clients/trailhead-ui/GUIDE.md`.
