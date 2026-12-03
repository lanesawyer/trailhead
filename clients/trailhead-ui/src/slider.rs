//! A slider over feathers' `FeathersSlider`, which feathers styles and drives.
//!
//! Ported from bevy-data-explorer's `widgets/slider.rs`.

use bevy::feathers::controls::FeathersSlider;
use bevy::feathers::theme::UiTheme;
use bevy::feathers::tokens;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::{Slider, SliderPrecision, SliderValue, TrackClick};

/// A slider over `range`, showing its value to `decimals` places.
///
/// The kit adds `bevy::ui_widgets::slider_self_update`, so a click, a drag or a key writes the value back, held to the
/// range; read `SliderValue`, or observe `ValueChange<f32>` on the slider.
///
/// `SliderPrecision` is added because feathers' own scene leaves it out: it is what rounds a click or a drag to
/// `decimals` places, and how many places the value is shown to.
///
/// Feathers hands the track `TrackClick::Drag`, which treats a click anywhere on the track as the start of a drag from
/// wherever the value already was: clicking halfway didn't set it to halfway, it just took hold. `TrackClick::Snap`
/// puts it where it was clicked, which is what a track is for. Dragging from there still works: the drag records the
/// value at the moment it starts, which is the snapped one.
pub fn slider(value: f32, range: (f32, f32), decimals: i32) -> impl Scene {
    bsn! {
        @FeathersSlider {
            @min: { range.0 },
            @max: { range.1 }
        }
        SliderValue({ value })
        // After the scene, so this patches the track behavior it set.
        Slider { track_click: { TrackClick::Snap } }
        SliderPrecision({ decimals })
    }
}

/// Paint every slider in the theme now in place.
///
/// Feathers draws a slider's bar as a gradient it colors itself, and only when the slider is spawned, hovered, pressed
/// or disabled, never when the theme changes. So a slider built before the theme settled stayed feathers' own blue
/// until the pointer passed over it. The same tokens feathers would choose, chosen again.
#[expect(clippy::type_complexity)]
pub(crate) fn repaint_sliders(
    theme: Res<UiTheme>,
    mut sliders: Query<
        (Has<InteractionDisabled>, Has<Pressed>, &Hovered, &mut BackgroundGradient),
        With<FeathersSlider>,
    >,
) {
    for (disabled, pressed, hovered, mut gradient) in &mut sliders {
        let (bar, track) = if disabled {
            (tokens::SLIDER_BAR_DISABLED, tokens::SLIDER_BG_DISABLED)
        } else if pressed {
            (tokens::SLIDER_BAR_PRESSED, tokens::SLIDER_BG_PRESSED)
        } else if hovered.0 {
            (tokens::SLIDER_BAR_HOVER, tokens::SLIDER_BG_HOVER)
        } else {
            (tokens::SLIDER_BAR, tokens::SLIDER_BG)
        };
        let (bar, track) = (theme.color(&bar), theme.color(&track));
        if let [Gradient::Linear(linear)] = &mut gradient.0[..]
            && let [first, second, third, fourth] = &mut linear.stops[..]
        {
            first.color = bar;
            second.color = bar;
            third.color = track;
            fourth.color = track;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::{Pointer, PointerPress};
    use bevy::picking::pointer::{Location, PointerButton, PointerId};
    use bevy::ui::UiGlobalTransform;
    use bevy::ui_widgets::{SetSliderValue, SliderValueChange};

    use super::*;
    use crate::test_support::settle;

    /// An app with a slider from 0 to 10 at `value`, shown to one place, writing its value back as the kit does.
    fn app(value: f32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .add_plugins((bevy::ui_widgets::SliderPlugin, bevy::feathers::controls::SliderPlugin))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>()
            .init_resource::<UiScale>()
            .insert_resource(crate::theme::Theme::new().resource())
            .add_observer(bevy::ui_widgets::slider_self_update);
        let slider = app.world_mut().commands().spawn_scene(slider(value, (0.0, 10.0), 1)).id();
        settle(&mut app);
        (app, slider)
    }

    fn value(app: &App, slider: Entity) -> f32 {
        app.world().get::<SliderValue>(slider).unwrap().0
    }

    /// The words the slider shows its value in.
    fn shown(app: &mut App, slider: Entity) -> String {
        let words = app.world_mut().run_system_once(move |children: Query<&Children>, texts: Query<&Text>| {
            children.iter_descendants(slider).find_map(|e| texts.get(e).ok()).map(|t| t.0.clone())
        });
        words.unwrap().unwrap()
    }

    #[test]
    fn a_click_on_the_track_sets_the_value_where_it_lands_to_its_places() {
        let (mut app, slider) = app(2.0);
        assert_eq!(shown(&mut app, slider), "2.0");
        let entities = |app: &mut App| {
            let mut all: Vec<Entity> = app.world_mut().query::<Entity>().iter(app.world()).collect();
            all.sort();
            all
        };
        let before = entities(&mut app);
        // A track 100 wide centred on the origin: a press 25.3 right of its middle is 75.3% along it.
        let size = Vec2::new(100.0, 24.0);
        app.world_mut()
            .entity_mut(slider)
            .insert((ComputedNode { size, inverse_scale_factor: 1.0, ..default() }, UiGlobalTransform::default()));
        let target = NormalizedRenderTarget::None { width: 1, height: 1 };
        let pointer = Pointer::new(PointerId::Mouse, Location { target, position: Vec2::new(25.3, 0.0) });
        let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
        app.world_mut().trigger(PointerPress {
            entity: slider,
            pointer,
            button: PointerButton::Primary,
            hit,
            count: 1,
        });
        settle(&mut app);
        assert_eq!(value(&app, slider), 7.5, "the kit wrote the value back, rounded to one place");
        assert_eq!(shown(&mut app, slider), "7.5");
        assert_eq!(before, entities(&mut app), "the slider is changed in place");
    }

    #[test]
    fn a_value_asked_for_past_either_end_is_held_to_the_range() {
        let (mut app, slider) = app(5.0);
        let set = |app: &mut App, change| {
            app.world_mut().trigger(SetSliderValue { entity: slider, change });
            settle(app);
            value(app, slider)
        };
        assert_eq!(set(&mut app, SliderValueChange::Absolute(25.0)), 10.0);
        assert_eq!(shown(&mut app, slider), "10.0");
        assert_eq!(set(&mut app, SliderValueChange::Relative(-40.0)), 0.0);
        assert_eq!(shown(&mut app, slider), "0.0");
    }
}
