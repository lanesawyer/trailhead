# trailhead-ui

A UI kit for [Bevy](https://bevyengine.org) 0.20: the controls and surfaces an app's views are built from (buttons,
selects, text fields, panels, modals, menus, sidebars, tables and more), drawn in one theme, laid out in named sizes and
spacing, with the [Lucide](https://lucide.dev) icon font embedded.

It is a design kit on top of Bevy's own `bevy_feathers` and `bevy_ui_widgets`, not a UI framework. Feathers supplies
the controls' behaviour and much of their look; the kit gives them one theme of named color tokens, sizes and spacing,
and adds the widgets feathers does not have yet. Where feathers has a control the kit wraps it rather than drawing its
own, and fixes go upstream where they can, so the kit is meant to shrink as feathers grows.

The kit is developed in the [Trailhead](https://github.com/lanesawyer/trailhead) repository, whose apps are its first
users, but it knows nothing of Trailhead.

## Bevy version

trailhead-ui targets Bevy 0.20. It depends on `bevy` with default features off and turns on only what a UI needs
(`bevy_ui_widgets`, `bevy_feathers`, `bevy_scene`, `ui_picking`, `ui_bevy_render`, `default_font` and a few more); an
app adds the rest, such as windowing, itself.

## A minimal app

A window with a panel holding a text field and a button that reads it:

```rust,no_run
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use trailhead_ui::{ButtonKind, Icon, Theme, ThemePlugin, UiPlugin, button, field, panel, text_input};

#[derive(Component, Clone, Default)]
struct NameField;

#[derive(Component, Clone, Default)]
struct SaveButton;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        // The theme every widget is drawn in; it also adds feathers' plugins.
        .add_plugins(ThemePlugin::new(Theme::new()))
        // What the widgets need at run time: the icon font, hints, modals, the kit's per-frame systems.
        .add_plugins(UiPlugin)
        .add_systems(Startup, setup)
        .add_observer(save)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn_scene(bsn! {
        @panel()
        Children [
            @field("Name", bsn_list! { @text_input(1.0, bsn! { NameField }) }),
            (@button("Save", Some(Icon::Check), ButtonKind::Primary) SaveButton),
        ]
    });
}

fn save(activate: On<Activate>, buttons: Query<(), With<SaveButton>>, fields: Query<&EditableText, With<NameField>>) {
    if buttons.contains(activate.entity)
        && let Ok(name) = fields.single()
    {
        info!("saved {}", name.value());
    }
}
```

Without `ThemePlugin` no color is set and feathers draws every control fuchsia. An app's systems that spawn or change
widgets run before the kit's, which are in the `UiPlace` system set in `Update`.

## Testing an app

With the `test-support` feature on in `[dev-dependencies]`, `test_support::headless` builds an app with the kit's
plugins and a theme but no window or GPU, so a test spawns an app's views, drives them and reads what they show:

```rust
use bevy::prelude::*;
use trailhead_ui::test_support::{headless, settle};
use trailhead_ui::{Theme, size, text};

#[derive(Component)]
struct Greeting;

let mut app = headless(Theme::new());
app.add_systems(Startup, |mut commands: Commands| {
    commands.queue_spawn_scene(text("Hello", size::BODY)).insert(Greeting);
});
settle(&mut app);
let world = app.world_mut();
let greeting = world.query_filtered::<&Text, With<Greeting>>().single(world).unwrap();
assert_eq!(greeting.0, "Hello");
```

## Feature flags

| Feature | What it adds |
| --- | --- |
| `test-support` | The `test_support` module, for an app's tests: `headless(theme)`, an app with the kit's plugins and the theme but no window or GPU; `settle`, which runs an app until spawned scenes have landed; and `press_key` / `press_escape`, which press a key on a focused entity. Turn it on in `[dev-dependencies]`. |

No feature is on by default.

## Widgets

| Family | Widgets |
| --- | --- |
| Text and icons | `text`, `text_dim`, `text_toned`, `text_mono`, `text_truncated`, `icon_text`, `Icon` |
| Buttons | `button`, `tool_button`, `button_group`, `link_button`, `check_circle`, `HoverTone` |
| Choices | `select`, `select_toned`, `select_iconed`, `toggle_switch`, `slider`, `spawn_choice_tile` |
| Text entry | `text_input`, `field`, `field_well`, `spawn_search_field`, `inline_text`, `inline_field`, `copy_block`, `value_list` |
| Surfaces | `panel`, `section`, `row`, `list_card`, `panel_header`, `open_modal`, `spawn_icon_menu`, `Hint` |
| Navigation | `sidebar`, `nav_item`, `nav_heading`, `rail`, `rail_item`, `tab_strip`, `tab`, `spawn_settings_tabs` |
| Status | `notice`, `chip`, `badge`, `count_badge`, `progress_bar`, `meter`, `skeleton`, `bubble`, `message` |
| Lists and tables | `Keyed`, `ReorderList`, `table_head`, `table_row`, `spawn_accordion`, `dropdown_list` |
| Scrolling and space | `ScrollBoth`, `ScrollDown`, `scrollbar`, `spawn_canvas`, `spawn_graph` |
| Pictures | `spawn_picture`, `open_picture_view`, `png_image` |
| In-place updates and motion | `patch_node`, `set_text`, `set_display`, `ease_in`, `ease_out`, `BackgroundFade` |
| Sizes and spacing | `size`, `space`, `radius`, `stroke`, `extent`, `layer`, `TextSize` |

Most widgets are scenes (`fn x(..) -> impl Scene`), spawned with `spawn_scene` or placed in another scene with `@x(..)`.
Those whose insides the caller fills or keeps hold of are `spawn_x(commands, ..)` functions returning their parts.

## Theming

A view never names a color. It names a `Token`, a meaning such as a surface, dim text or a status, and puts it on a
node with `BackgroundTone`, `BorderTone` or `TextTone`. The `Theme` maps each token to a color; it is painted dark from
feathers' dark theme and worn light by turning it over, and it can take the desktop's accent color. An app starts from
`Theme::new()`, aliases tokens of its own to the kit's meanings with `Theme::alias`, paints only colors that encode data
(a status column, a priority) with `Theme::paint`, and hands it to `ThemePlugin`. Whether light, dark or the desktop's
is worn is the `Appearance` resource; changing it repaints every node in place.

## More

`GUIDE.md`, beside this file, is the full guide: every public item and how it is updated in place, the color, size,
spacing, icon and layer tables, the rules the kit follows and why, recipes, and the lint (`trailhead_ui::lint`) that
keeps an app's views on the kit.

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your
option. The embedded Lucide icon font is under the ISC license, in `src/assets/LUCIDE-LICENSE`.
