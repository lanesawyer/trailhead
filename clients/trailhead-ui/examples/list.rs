//! A page with a title and a list kept in step with data: the page is spawned once when its state is entered, the
//! lines follow their view models through `Keyed`, and a changed line has its texts set in place.
//!
//! `cargo run -p trailhead-ui --example list`

// region: recipe
use bevy::prelude::*;
use trailhead_ui::{BesideRail, Keyed, Surface, beside_rail, row, set_text, size, space, text, text_dim};
// endregion: recipe

use trailhead_ui::{Theme, ThemePlugin, UiPlugin};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, ThemePlugin::new(Theme::new()), UiPlugin, ListExample))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(Update, tick)
        .run();
}

/// The views of the example's window; it has one.
#[derive(States, Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
enum MyView {
    #[default]
    Lines,
}

/// The example's state and its page.
struct ListExample;

impl Plugin for ListExample {
    fn build(&self, app: &mut App) {
        app.init_state::<MyView>().insert_resource(Wanted(vec![
            Line { name: "Apples".into(), count: 3 },
            Line { name: "Pears".into(), count: 0 },
        ]));
        // region: register
        app.init_resource::<Wanted>()
            .init_resource::<Lines>()
            .add_systems(OnEnter(MyView::Lines), spawn_page)
            .add_systems(OnExit(MyView::Lines), despawn_page)
            .add_systems(Update, sync_lines.run_if(in_state(MyView::Lines)));
        // endregion: register
    }
}

/// Stands in for the app's logic: once a second a count goes up, and every few seconds a line comes or goes.
fn tick(time: Res<Time>, mut wanted: ResMut<Wanted>, mut seconds: Local<u32>) {
    if time.elapsed_secs() as u32 <= *seconds {
        return;
    }
    *seconds += 1;
    if let Some(line) = wanted.0.first_mut() {
        line.count += 1;
    }
    match *seconds % 4 {
        0 => wanted.0.push(Line { name: format!("Plums {}", *seconds), count: 1 }),
        2 if wanted.0.len() > 2 => {
            wanted.0.remove(2);
        }
        _ => {}
    }
}

// region: recipe
/// One line's view model: what it shows, compared by `Keyed` to decide whether to update it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub count: usize,
}

/// The lines the page should show, kept by the app's logic.
#[derive(Resource, Default)]
pub struct Wanted(pub Vec<Line>);

#[derive(Component)]
struct LinesPage;

/// The node the lines are kept under: it holds nothing else.
#[derive(Component)]
struct LinesBody;

/// Which text of a line this is, for updating it in place.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LineText {
    #[default]
    Name,
    Count,
}

/// The lines' entities, by key.
#[derive(Resource, Default)]
struct Lines(Keyed<Line>);

fn spawn_page(mut commands: Commands, mut lines: ResMut<Lines>) {
    // The lines of a page drawn before went with it.
    lines.0 = Keyed::default();
    let page = commands
        .spawn((
            LinesPage,
            BesideRail,
            Surface::Window,
            Node {
                flex_direction: FlexDirection::Column,
                min_width: px(0),
                min_height: px(0),
                padding: UiRect::all(px(space::PANEL_INSET)),
                row_gap: px(space::GROUPS),
                ..beside_rail()
            },
        ))
        .id();
    commands.queue_spawn_scene(text("Lines", size::TITLE)).insert(ChildOf(page));
    commands.spawn((
        Node { flex_direction: FlexDirection::Column, row_gap: px(space::ROWS), ..default() },
        LinesBody,
        ChildOf(page),
    ));
}

fn despawn_page(mut commands: Commands, pages: Query<Entity, With<LinesPage>>) {
    for page in &pages {
        commands.entity(page).despawn();
    }
}

/// A new line's scene.
fn line_scene(line: &Line) -> impl Scene {
    let (name, count) = (line.name.clone(), line.count.to_string());
    bsn! {
        @row()
        Children [
            @text(name, size::BODY) LineText::Name
            --
            @text_dim(count, size::SECONDARY) LineText::Count
        ]
    }
}

/// One line per wanted item, spawned, moved, updated or despawned by key; nothing else is touched.
fn sync_lines(
    wanted: Res<Wanted>,
    body: Query<Entity, With<LinesBody>>,
    children: Query<&Children>,
    parts: Query<&LineText>,
    mut texts: Query<&mut Text>,
    mut lines: ResMut<Lines>,
    mut commands: Commands,
) {
    let Ok(body) = body.single() else { return };
    let wanted = [(body, wanted.0.iter().map(|l| (l.name.clone(), l.clone())).collect::<Vec<_>>())];
    lines.0.sync(
        &mut commands,
        &wanted,
        |commands, _, line| commands.spawn_scene(line_scene(line)).id(),
        |_, entity, line| {
            for e in children.iter_descendants(entity) {
                let Ok(part) = parts.get(e) else { continue };
                let words = match part {
                    LineText::Name => line.name.clone(),
                    LineText::Count => line.count.to_string(),
                };
                if let Ok(text) = texts.get_mut(e) {
                    set_text(text, &words);
                }
            }
        },
    );
}
// endregion: recipe

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;

    /// The example under `MinimalPlugins`, with what the kit's scenes need and no window.
    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_plugins((UiPlugin, ListExample));
        app
    }

    fn settle(app: &mut App) {
        for _ in 0..3 {
            app.update();
        }
    }

    /// Each line's name and count as shown, in order, and every entity under the body.
    fn shown(app: &mut App) -> (Vec<(String, String)>, Vec<Entity>) {
        let world = app.world_mut();
        let body = world.query_filtered::<Entity, With<LinesBody>>().single(world).unwrap();
        let lines: Vec<Entity> = world.get::<Children>(body).map(|c| c.to_vec()).unwrap_or_default();
        let mut parts = world.query::<(&LineText, &Text)>();
        let mut rows = Vec::new();
        let mut all = lines.clone();
        for line in lines {
            let (mut name, mut count) = (String::new(), String::new());
            let descendants: Vec<Entity> = world.query::<&Children>().query(world).iter_descendants(line).collect();
            for e in descendants {
                all.push(e);
                if let Ok((part, text)) = parts.get(world, e) {
                    match part {
                        LineText::Name => name.clone_from(&text.0),
                        LineText::Count => count.clone_from(&text.0),
                    }
                }
            }
            rows.push((name, count));
        }
        (rows, all)
    }

    fn rows(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(n, c)| (n.to_string(), c.to_string())).collect()
    }

    #[test]
    fn the_lines_follow_the_data_and_a_change_is_made_in_place() {
        let mut app = headless();
        settle(&mut app);
        let (before, entities) = shown(&mut app);
        assert_eq!(before, rows(&[("Apples", "3"), ("Pears", "0")]));

        app.world_mut().resource_mut::<Wanted>().0[0].count = 4;
        settle(&mut app);
        let (after, same) = shown(&mut app);
        assert_eq!(after, rows(&[("Apples", "4"), ("Pears", "0")]));
        assert_eq!(same, entities, "a changed count is set in place, nothing respawned");

        let mut wanted = app.world_mut().resource_mut::<Wanted>();
        wanted.0.reverse();
        wanted.0.push(Line { name: "Plums".into(), count: 1 });
        settle(&mut app);
        assert_eq!(shown(&mut app).0, rows(&[("Pears", "0"), ("Apples", "4"), ("Plums", "1")]));
    }
}
