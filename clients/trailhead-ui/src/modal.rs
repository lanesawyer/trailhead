//! The one modal every form and dialog uses (ported from bevy-data-explorer's `widgets/modal.rs`): feathers'
//! `FeathersDialog` on a backdrop covering the window, centered, with a title and a close X.
//!
//! - **Closing.** The X, Escape and a click outside all end as feathers' `RequestClose`, and [`ModalPlugin`] answers it
//!   by despawning the modal. Feathers' own Escape reaches the backdrop only while something in the modal has the
//!   keyboard, and a click on the modal's text takes the keyboard away, so an Escape that starts outside every modal
//!   asks the newest one to close too (from bevy-data-explorer). That is the default for every modal, so no form can opt out by accident; one that can't
//!   close right now (a save in flight) says so with [`ModalLocked`] and stays. [`ModalClosed`] is sent first, for the
//!   owner to drop what it holds.
//! - **Focus.** Feathers' dialog keeps Tab inside it, but would hand the keyboard to the last control and draw a focus
//!   ring there. So a modal opens with the keyboard on its title (which takes focus without joining the Tab order), or,
//!   for a form, on the control that carries [`ModalFocus`] (a form's first field). The one rule: a modal focuses
//!   its first thing to act on, and one with nothing to type into focuses its title.
//! - **Never taller than the window.** The frame is capped to [`extent::MODAL_MAX_HEIGHT_VH`] of the window and only the body
//!   scrolls, with the kit's scrollbar, so the footer (Save, Cancel) stays in view.
//! - **Inset like a panel.** The dialog's padding is [`space::PANEL_INSET`], not feathers' narrower one, so the body's
//!   scrollbar sits in it as it does in every panel instead of hanging over the edge.
//! - **Use.** A marker type implements [`Modal`] (title, width); [`open_modal`] spawns it. Once it has spawned,
//!   [`ModalSlots`] on the root names the [`ModalBody`] to fill, the [`ModalFooter`] for its buttons and the header's
//!   tools, for controls beside the X. Close it by
//!   despawning the root. Layering is [`super::layer::MODAL`].

use bevy::feathers::controls::FeathersDialog;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, ModalDialog, RequestClose};

use super::{
    HintBounds, PanelTitle, PanelTools, ScrollDown, extent, layer, panel_header, scroll_body_node, scroll_frame_node,
    scrollbar, space,
};

/// A kind of modal: a marker component that says what its title and width are.
pub trait Modal: Component {
    /// The words in the modal's header, beside its X.
    fn title(&self) -> String;
    /// How wide the modal is, in UI pixels; [`extent::MODAL_WIDTH`] unless the modal says otherwise.
    fn width(&self) -> f32 {
        extent::MODAL_WIDTH
    }
    /// Whether the modal takes all the height it may ([`extent::MODAL_MAX_HEIGHT_VH`]) rather than its content's: for a detail view,
    /// which reads better at a steady size than one that jumps with what is in it.
    fn tall(&self) -> bool {
        false
    }
    /// Whether the modal takes all the width it may ([`extent::MODAL_MAX_WIDTH_VW`]) instead of [`Modal::width`]: with
    /// [`Modal::tall`], for a modal that holds a whole area of the app at one size (settings, whichever tab is shown).
    fn wide(&self) -> bool {
        false
    }
}

/// The backdrop that covers the window, which every modal's entity is.
#[derive(Component, Clone, Default)]
pub struct ModalRoot;

/// The box inside the dialog that is capped to the window's height.
#[derive(Component, Clone, Default)]
pub struct ModalFrame;

/// Where the modal's content goes; it scrolls.
#[derive(Component, Clone, Default)]
pub struct ModalBody;

/// Where the modal's buttons go; it never scrolls away.
#[derive(Component, Clone, Default)]
pub struct ModalFooter;

/// Put on a control inside a modal (a form's first text field) to give it the keyboard when it appears, instead of the
/// modal's title.
#[derive(Component, Clone, Default)]
pub struct ModalFocus;

/// Put on a modal's root while it can't close: a request to close it is ignored.
#[derive(Component, Clone, Default)]
pub struct ModalLocked;

/// On a modal's root once it has spawned: the nodes to fill.
#[derive(Component, Clone, Copy, Debug)]
pub struct ModalSlots {
    /// The [`ModalBody`], which scrolls, for the modal's contents.
    pub body: Entity,
    /// The [`ModalFooter`], for the modal's buttons (Save, Cancel), which stays in view.
    pub footer: Entity,
    /// The header's [`PanelTools`], ending with the X: a modal's own header controls go in at its start.
    pub tools: Entity,
}

/// A modal is about to be despawned because it was asked to close.
#[derive(Event, Clone, Copy, Debug)]
pub struct ModalClosed {
    /// The modal's root, as [`open_modal`] returned it.
    pub modal: Entity,
}

/// Opens `modal` over everything in the window, and returns its root.
pub fn open_modal<M: Modal>(commands: &mut Commands, modal: M) -> Entity {
    let width = if modal.wide() { vw(extent::MODAL_MAX_WIDTH_VW) } else { px(modal.width()) };
    let (title, tall) = (modal.title(), modal.tall());
    commands
        .spawn_scene(bsn! {
            @FeathersDialog {
                @contents: { frame(title, width, tall) },
            }
            GlobalZIndex({ layer::MODAL })
        })
        .insert((Name::new("modal"), ModalRoot, modal))
        .id()
}

fn frame(title: String, width: Val, tall: bool) -> Box<dyn SceneList> {
    Box::new(bsn_list! {
        ~{ frame_node(width, tall) }
        ModalFrame
        HintBounds
        Children [
            @panel_header(title)
            --
            // The body's box may shrink below its content, so the body scrolls and the footer keeps its place, and grows
            // into a tall modal's height.
            ~{ scroll_frame_node(1.0) }
            Children [
                // Grows into a tall modal's height too, so content can fill it (the settings Logs page's list).
                ~{ scroll_body_node(space::ROWS, 1.0) }
                ModalBody
                ScrollDown
            ]
            --
            Node { column_gap: { px(space::CONTROLS) }, align_items: AlignItems::Center, flex_shrink: 0.0 }
            ModalFooter
        ]
    })
}

/// The box inside the dialog, `width` wide unless the window is narrower and as tall as its content or, `tall`, as
/// [`extent::MODAL_MAX_HEIGHT_VH`]. Its caps are shares of the window (`vw`, `vh`), which a larger [`TextSize`](crate::TextSize) does
/// not grow, so a modal whose width in UI pixels comes out wider than the window at 200% is still held inside it.
fn frame_node(width: Val, tall: bool) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(space::ROWS),
        width,
        height: if tall { vh(extent::MODAL_MAX_HEIGHT_VH) } else { Val::Auto },
        max_width: vw(extent::MODAL_MAX_WIDTH_VW),
        max_height: vh(extent::MODAL_MAX_HEIGHT_VH),
        ..default()
    }
}

/// Despawns a modal asked to close, unless it is locked.
fn on_request_close(
    mut close: On<RequestClose>,
    roots: Query<Has<ModalLocked>, With<ModalRoot>>,
    mut commands: Commands,
) {
    let Ok(locked) = roots.get(close.event_target()) else { return };
    close.propagate(false);
    if !locked {
        let modal = close.event_target();
        commands.trigger(ModalClosed { modal });
        commands.entity(modal).despawn();
    }
}

/// The modals up, in the order they opened.
#[derive(Resource, Default)]
struct OpenModals(Vec<Entity>);

fn on_opened(opened: On<Add<ModalRoot>>, mut open: ResMut<OpenModals>) {
    open.0.push(opened.entity);
}

fn on_gone(gone: On<Remove<ModalRoot>>, mut open: ResMut<OpenModals>) {
    open.0.retain(|root| *root != gone.entity);
}

/// An Escape that starts outside every modal (nothing has the keyboard, so it goes to the window) asks the newest modal
/// to close. One that starts inside a modal is feathers', which sends the same request from the backdrop.
fn close_on_escape(
    key: On<FocusedInput<KeyboardInput>>,
    open: Res<OpenModals>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    // The press bubbles up from where it started; act once, there.
    let start = key.original_event_target();
    if key.event_target() != start {
        return;
    }
    let pressed = &key.input;
    if pressed.key_code != KeyCode::Escape || !pressed.state.is_pressed() || pressed.repeat {
        return;
    }
    if open.0.contains(&start) || parents.iter_ancestors(start).any(|e| open.0.contains(&e)) {
        return;
    }
    if let Some(newest) = open.0.last() {
        commands.trigger(RequestClose { source: *newest });
    }
}

/// Finds a new modal's body and footer, gives the body its scrollbar and the dialog a panel's inset for it to sit in.
#[expect(clippy::too_many_arguments)]
fn link_slots(
    bodies: Query<Entity, Added<ModalBody>>,
    parents: Query<&ChildOf>,
    mut dialogs: Query<&mut Node, With<ModalDialog>>,
    roots: Query<(), With<ModalRoot>>,
    footers: Query<Entity, With<ModalFooter>>,
    tools: Query<Entity, With<PanelTools>>,
    titles: Query<Entity, With<PanelTitle>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    for body in &bodies {
        let Some(root) = parents.iter_ancestors(body).find(|e| roots.contains(*e)) else { continue };
        let inside = |e: &Entity| parents.iter_ancestors(*e).any(|a| a == root);
        let Some(footer) = footers.iter().find(inside) else { continue };
        let Some(tools) = tools.iter().find(inside) else { continue };
        if let Some(dialog) = parents.iter_ancestors(body).find(|e| dialogs.contains(*e))
            && let Ok(mut node) = dialogs.get_mut(dialog)
        {
            node.padding = UiRect::all(px(space::PANEL_INSET));
        }
        if let Ok(holder) = parents.get(body) {
            commands.queue_spawn_scene(scrollbar(body, ControlOrientation::Vertical)).insert(ChildOf(holder.parent()));
        }
        commands.entity(root).insert(ModalSlots { body, footer, tools });
        // The keyboard starts on the title; a [`ModalFocus`] control takes it from there.
        if let Some(title) = titles.iter().find(inside) {
            commands.entity(title).insert(TabIndex(-1));
            focus.set(title, FocusCause::Navigated);
        }
    }
}

/// Gives a [`ModalFocus`] control the keyboard when it appears.
fn focus_requested(new: Query<Entity, Added<ModalFocus>>, mut focus: ResMut<InputFocus>) {
    if let Some(wanted) = new.iter().last() {
        focus.set(wanted, FocusCause::Navigated);
    }
}

/// The modal's behavior: closing and finding its slots.
pub struct ModalPlugin;

impl Plugin for ModalPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InputFocus>()
            .init_resource::<OpenModals>()
            .add_observer(on_opened)
            .add_observer(on_gone)
            .add_observer(on_request_close)
            .add_observer(close_on_escape)
            .add_systems(Update, (link_slots, focus_requested).chain());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A modal's frame laid out on the test screen (800 by 600) at `ui_scale`, in logical pixels.
    fn frame_size(width: Val, tall: bool, ui_scale: f32) -> Vec2 {
        let mut app = crate::layout_test::layout_app(1.0, ui_scale);
        let frame = app.world_mut().spawn(frame_node(width, tall)).id();
        app.world_mut().spawn((Node { width: px(10), height: px(10), ..default() }, ChildOf(frame)));
        app.update();
        let node = app.world().get::<ComputedNode>(frame).unwrap();
        node.size() * node.inverse_scale_factor() * ui_scale
    }

    #[test]
    fn a_modal_is_held_inside_the_window_whatever_the_text_size() {
        let width = px(extent::MODAL_WIDTH);
        assert_eq!(frame_size(width, true, 1.0), Vec2::new(640.0, 480.0));
        // 640 UI pixels are 960 logical ones at 150% and 1280 at 200%: held to 85% of the window, 680.
        assert_eq!(frame_size(width, true, 1.5), Vec2::new(680.0, 480.0));
        assert_eq!(frame_size(width, true, 2.0), Vec2::new(680.0, 480.0));
        // A short one grows with its content and the text size, within the same caps.
        assert_eq!(frame_size(px(200), false, 1.5), Vec2::new(300.0, 15.0));
    }

    #[derive(Component)]
    struct Test;

    impl Modal for Test {
        fn title(&self) -> String {
            "Test".into()
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .add_plugins(ModalPlugin);
        // A real window registers `Window`, which a key press needs to bubble up the hierarchy.
        app.world_mut().spawn(Window::default());
        app
    }

    fn window(app: &mut App) -> Entity {
        app.world_mut().query_filtered::<Entity, With<Window>>().single(app.world()).unwrap()
    }

    fn open(app: &mut App) -> Entity {
        let modal = open_modal(&mut app.world_mut().commands(), Test);
        app.world_mut().flush();
        for _ in 0..3 {
            app.update();
        }
        modal
    }

    fn count(app: &mut App) -> usize {
        app.world_mut().query_filtered::<(), With<ModalRoot>>().iter(app.world()).count()
    }

    #[test]
    fn opening_spawns_one_modal_with_its_slots_above_everything() {
        let mut app = app();
        let modal = open(&mut app);
        assert_eq!(count(&mut app), 1);
        assert!(app.world().get::<Test>(modal).is_some());
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        assert!(app.world().get::<PanelTools>(slots.tools).is_some());
        let tools = app.world().get::<Children>(slots.tools).map_or(0, |c| c.len());
        assert_eq!(tools, 1, "the tools hold the X until the modal adds its own");
        assert_eq!(app.world().get::<GlobalZIndex>(modal).map(|z| z.0), Some(layer::MODAL));
    }

    #[test]
    fn a_modal_opens_with_the_keyboard_on_its_title() {
        let mut app = app();
        open(&mut app);
        let title = app.world_mut().query_filtered::<Entity, With<PanelTitle>>().single(app.world()).unwrap();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(title));
        assert_eq!(app.world().get::<TabIndex>(title), Some(&TabIndex(-1)));
    }

    #[test]
    fn a_control_marked_for_focus_takes_the_keyboard_from_the_title() {
        let mut app = app();
        let modal = open(&mut app);
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        let field = app.world_mut().spawn((ModalFocus, ChildOf(slots.body))).id();
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    }

    #[test]
    fn a_request_to_close_from_inside_despawns_it_and_says_so() {
        let mut app = app();
        let closed = Arc::new(AtomicUsize::new(0));
        let seen = closed.clone();
        app.add_observer(move |_: On<ModalClosed>| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        let modal = open(&mut app);
        // The close X is a button inside the dialog; its request climbs to the root.
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        app.world_mut().trigger(RequestClose { source: slots.footer });
        app.update();
        assert_eq!(count(&mut app), 0);
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn escape_and_a_click_outside_ask_the_root_to_close_it() {
        let mut app = app();
        let modal = open(&mut app);
        // Feathers sends both from the backdrop, which is the root itself.
        app.world_mut().trigger(RequestClose { source: modal });
        app.update();
        assert_eq!(count(&mut app), 0);
    }

    fn escape(app: &mut App, from: Entity) {
        crate::test_support::press_escape(app.world_mut(), from);
        app.update();
    }

    #[test]
    fn escape_with_nothing_focused_closes_the_newest_modal_and_says_so_once() {
        let mut app = app();
        let closed = Arc::new(AtomicUsize::new(0));
        let seen = closed.clone();
        app.add_observer(move |_: On<ModalClosed>| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        // The older one's entity has the higher index: the newer takes the place of one that is gone.
        let gone: Vec<Entity> = (0..1000).map(|_| app.world_mut().spawn_empty().id()).collect();
        let older = open(&mut app);
        for entity in gone {
            app.world_mut().despawn(entity);
        }
        let newer = open(&mut app);
        assert!(newer.index() < older.index());
        // With nothing focused, the press goes to the window.
        let window = window(&mut app);
        escape(&mut app, window);
        assert!(app.world().get_entity(newer).is_err());
        assert!(app.world().get_entity(older).is_ok());
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn escape_inside_a_modal_is_left_to_feathers() {
        let mut app = app();
        let modal = open(&mut app);
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        escape(&mut app, slots.body);
        // Feathers' barrier isn't in this app, so the modal stays: the kit sent nothing of its own.
        assert_eq!(count(&mut app), 1);
    }

    /// An app with feathers' own dialog observers, which turn Escape and a click on the backdrop into `RequestClose`.
    fn feathers_app() -> App {
        let mut app = app();
        app.init_resource::<bevy::input_focus::InputFocusVisible>().add_plugins(bevy::ui_widgets::ModalDialogPlugin);
        app
    }

    fn press(app: &mut App, on: Entity) {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::{Pointer, PointerPress};
        use bevy::picking::pointer::{Location, PointerButton, PointerId};
        let location = Location { target: NormalizedRenderTarget::None { width: 1, height: 1 }, position: Vec2::ZERO };
        app.world_mut().trigger(PointerPress {
            entity: on,
            pointer: Pointer::new(PointerId::Mouse, location),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            count: 1,
        });
        app.update();
    }

    #[test]
    fn feathers_closes_the_modal_on_escape_with_the_dialog_focused() {
        let mut app = feathers_app();
        let modal = open(&mut app);
        let focused = app.world().resource::<InputFocus>().get().expect("the modal focuses its title");
        escape(&mut app, focused);
        assert!(app.world().get_entity(modal).is_err());
    }

    #[test]
    fn feathers_closes_the_modal_on_a_click_on_the_backdrop_but_not_in_the_dialog() {
        let mut app = feathers_app();
        let modal = open(&mut app);
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        press(&mut app, slots.body);
        assert_eq!(count(&mut app), 1, "a click inside the dialog leaves it open");
        press(&mut app, modal);
        assert_eq!(count(&mut app), 0);
    }

    #[test]
    fn a_locked_modal_stays() {
        let mut app = app();
        let modal = open(&mut app);
        app.world_mut().entity_mut(modal).insert(ModalLocked);
        app.world_mut().trigger(RequestClose { source: modal });
        app.update();
        assert_eq!(count(&mut app), 1);
    }

    #[test]
    fn the_body_scrolls_inside_a_frame_capped_to_the_window() {
        let mut app = app();
        let modal = open(&mut app);
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        let body = app.world().get::<Node>(slots.body).unwrap();
        assert_eq!(body.overflow, Overflow::scroll_y());
        assert_eq!(body.min_height, px(0));
        assert!(app.world().get::<ScrollDown>(slots.body).is_some());
        let frame = app.world_mut().query_filtered::<&Node, With<ModalFrame>>().single(app.world()).unwrap();
        assert_eq!(frame.max_height, vh(extent::MODAL_MAX_HEIGHT_VH));
        // The footer is not inside the body, so it stays in view.
        assert!(!app.world().get::<ChildOf>(slots.footer).is_some_and(|c| c.parent() == slots.body));
        // And the body got its scrollbar.
        let bars = app.world_mut().query::<&bevy::ui_widgets::Scrollbar>().iter(app.world()).count();
        assert_eq!(bars, 1);
    }

    #[derive(Component)]
    struct Tall;

    impl Modal for Tall {
        fn title(&self) -> String {
            "Tall".into()
        }
        fn tall(&self) -> bool {
            true
        }
    }

    #[test]
    fn the_dialog_is_inset_like_a_panel_so_the_scrollbar_fits_in_its_padding() {
        let mut app = app();
        open(&mut app);
        let dialog = app.world_mut().query_filtered::<&Node, With<ModalDialog>>().single(app.world()).unwrap();
        assert_eq!(dialog.padding, UiRect::all(px(space::PANEL_INSET)));
        assert!(crate::has_scrollbar_room(dialog));
    }

    #[derive(Component)]
    struct Wide;

    impl Modal for Wide {
        fn title(&self) -> String {
            "Wide".into()
        }
        fn wide(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_wide_modal_takes_all_the_width_it_may_and_others_their_own() {
        let mut app = app();
        open(&mut app);
        open_modal(&mut app.world_mut().commands(), Wide);
        app.world_mut().flush();
        for _ in 0..3 {
            app.update();
        }
        let mut widths: Vec<Val> =
            app.world_mut().query_filtered::<&Node, With<ModalFrame>>().iter(app.world()).map(|n| n.width).collect();
        widths.sort_by_key(|w| format!("{w:?}"));
        assert_eq!(widths, [px(extent::MODAL_WIDTH), vw(extent::MODAL_MAX_WIDTH_VW)]);
    }

    #[test]
    fn a_tall_modal_takes_all_the_height_it_may_and_others_their_contents() {
        let mut app = app();
        open(&mut app);
        let frame = app.world_mut().query_filtered::<&Node, With<ModalFrame>>().single(app.world()).unwrap();
        assert_eq!(frame.height, Val::Auto);
        let modal = open_modal(&mut app.world_mut().commands(), Tall);
        app.world_mut().flush();
        for _ in 0..3 {
            app.update();
        }
        let frames: Vec<Val> =
            app.world_mut().query_filtered::<&Node, With<ModalFrame>>().iter(app.world()).map(|n| n.height).collect();
        assert!(frames.contains(&vh(extent::MODAL_MAX_HEIGHT_VH)), "{frames:?}");
        // The body's box grows into the height, so the body fills it.
        let slots = *app.world().get::<ModalSlots>(modal).unwrap();
        let wrap = app.world().get::<ChildOf>(slots.body).unwrap().parent();
        assert_eq!(app.world().get::<Node>(wrap).unwrap().flex_grow, 1.0);
        assert_eq!(app.world().get::<Node>(slots.body).unwrap().flex_grow, 1.0, "and the body its box, to be filled");
    }
}
