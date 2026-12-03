//! A box to set text fields in.
//!
//! Ported from bevy-data-explorer's `widgets/field_well.rs`.

use bevy::prelude::*;

use crate::spacing::{radius, space, stroke};
use crate::theme::{BorderTone, Surface, token};

/// A box to set text fields in.
///
/// Feathers fills a field with the same gray as a pane's body and a menu, so a field placed straight in either can't
/// be seen. It is drawn to sit on a raised surface, a step lighter, and this is that surface standing alone, so a field
/// in it is lifted a step lighter again rather than drawn in the well's own gray.
pub fn field_well() -> impl Scene {
    bsn! {
        Node {
            flex_direction: { FlexDirection::Column },
            width: { percent(100) },
            row_gap: { px(space::ROWS) },
            padding: { UiRect::all(px(space::CONTROL_INSET)) },
            border: { UiRect::all(px(stroke::HAIRLINE)) },
            border_radius: { BorderRadius::all(px(radius::CONTROL)) },
        }
        Surface::Raised
        BorderTone({ token::SURFACE_RAISED })
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::{HierarchyPropagatePlugin, Propagate};
    use bevy::feathers::controls::FeathersTextInput;
    use bevy::feathers::theme::{SurfaceLevel, ThemeContext};

    use super::*;
    use crate::input::text_input;
    use crate::test_support::settle;

    #[test]
    fn a_field_in_a_well_is_drawn_against_a_raised_surface() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins((AssetPlugin::default(), bevy::scene::ScenePlugin))
            .add_plugins(HierarchyPropagatePlugin::<ThemeContext>::new(Update))
            .init_asset::<bevy::text::Font>()
            .init_asset::<Image>();
        let well =
            app.world_mut().commands().spawn_scene(bsn! { @field_well() Children [ @text_input(1.0, bsn! {}) ] }).id();
        settle(&mut app);
        let world = app.world_mut();
        assert_eq!(world.get::<Surface>(well), Some(&Surface::Raised));
        assert_eq!(world.get::<Propagate<ThemeContext>>(well).unwrap().0, ThemeContext(SurfaceLevel::Highest));
        let field = world.query_filtered::<Entity, With<FeathersTextInput>>().single(world).unwrap();
        assert_eq!(world.get::<ThemeContext>(field), Some(&ThemeContext(SurfaceLevel::Highest)));
    }
}
