//! Registers the SDK-supported settings without altering stock structure behavior.
#![deny(unsafe_code)]

use mod_api::{Hooks, Registrar, RegistrationContext, SettingSpec};

mod limits_core;
#[cfg(test)]
mod corners_core;

#[derive(Default)]
pub struct Colossus;

#[mod_api::sunrise_mod]
impl Hooks for Colossus {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        for s in limits_core::SETTINGS {
            let _ = registrar.register_setting(
                SettingSpec::range(s.id, s.label, s.min, s.max, 1.0, s.default)
                    .tooltip(s.tooltip),
            );
            let _ = registrar.categorize_setting(s.id, "colossus.settings.category");
        }
    }
}

// BLOCKED: needs a shared stock structure edit/update/persistence policy and a pre-job veto.
// BLOCKED: needs a world-scoped corner lifecycle observer and a Detect Size override.
// BLOCKED: needs the stock structure outline radius override and creative category registration.
// BLOCKED: needs a built-in jigsaw limits extension. No replacement structure type is registered.
