//! An app's observers, each added saying whether it hears its event only while the app is shown.
//!
//! A system an app adds takes `run_if(in_state(ActiveApp(ID)))`. An observer added with plain `add_observer` hears
//! every event of its type whatever app is shown, so one app could act on another's key or button. An app adds each
//! observer with one of [`AppObservers`]' two methods instead, and the shell's app lint (`lint::APP_OBSERVER`) finds a
//! bare `add_observer` in its sources:
//!
//! - [`AppObservers::add_app_observer`] for what the app's pages and keys do: Bevy runs it only while `ActiveApp` is
//!   the app (an observer's own run condition, checked before its system runs: a read of the state, no query).
//! - [`AppObservers::add_background_observer`] for what must run whichever app is shown: the app's logic, observing
//!   events the app triggers itself, and the controls on its settings pages, which are open over any app.
//!
//! The run condition says which app is shown, not whose entity it is: an observer of the kit's `Activate`, `Picked`,
//! `ValueChange` or `TextEntered` still checks the entity is its own, since the rail and the shell's panels are
//! pressed while the app is shown too.

use bevy::ecs::observer::IntoObserver;
use bevy::ecs::system::IntoObserverSystem;
use bevy::prelude::*;

use crate::{ActiveApp, AppId};

/// Adds an app's observers, each saying once whether it hears its event only while the app is shown.
pub trait AppObservers {
    /// Adds `observer`, which runs only while `app` is the app shown ([`ActiveApp`]). For what the app's pages and
    /// keys do.
    fn add_app_observer<E: EventPattern, M: 'static>(
        &mut self,
        app: AppId,
        observer: impl IntoObserverSystem<E, M>,
    ) -> &mut Self;

    /// Adds `observer`, which runs whichever app is shown, as `add_observer` does. For the app's logic, observing
    /// events it triggers itself, and for the controls on its settings pages, which are open over any app.
    fn add_background_observer<M>(&mut self, observer: impl IntoObserver<M>) -> &mut Self;
}

impl AppObservers for App {
    fn add_app_observer<E: EventPattern, M: 'static>(
        &mut self,
        app: AppId,
        observer: impl IntoObserverSystem<E, M>,
    ) -> &mut Self {
        self.add_observer(observer.run_if(in_state(ActiveApp(app))))
    }

    fn add_background_observer<M>(&mut self, observer: impl IntoObserver<M>) -> &mut Self {
        self.add_observer(observer)
    }
}
