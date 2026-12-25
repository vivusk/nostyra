//! Lookups in the core registry ([`CORES`]): by id, by system, by the user's choice
//! and by the library file that was loaded.

use crate::core_spec_types::CoreSpec;
use crate::core_specs::CORES;
use crate::system_specs::{system, AnalogSticks, SystemSpec, ALL_SYSTEMS};

/// Core by id.
pub fn core(id: &str) -> Option<&'static CoreSpec> {
    CORES.into_iter().find(|spec| spec.id == id)
}

/// The default core of `system_id` (the system's `default_core_id`), whatever the user
/// chose; see [`resolve_core`].
pub fn core_for_system(system_id: &str) -> Option<&'static CoreSpec> {
    system(system_id).and_then(|spec| core(spec.default_core_id))
}

/// Systems a core plays, in registry order.
pub fn systems_for_core(core_id: &str) -> Vec<&'static SystemSpec> {
    let Some(spec) = core(core_id) else {
        return Vec::new();
    };
    ALL_SYSTEMS
        .into_iter()
        .filter(|system| spec.systems.contains(&system.id))
        .collect()
}

/// Every core that plays `system_id`: the default core first, then the others in
/// registry order (empty for an unknown system).
pub fn cores_for_system(system_id: &str) -> Vec<&'static CoreSpec> {
    let Some(default) = core_for_system(system_id) else {
        return Vec::new();
    };
    let others = CORES
        .into_iter()
        .filter(|spec| spec.id != default.id && spec.systems.contains(&system_id));
    std::iter::once(default).chain(others).collect()
}

/// The core to play `system_id` with: `chosen` when that core plays the system, else
/// the default core.
pub fn resolve_core(system_id: &str, chosen: Option<&str>) -> Option<&'static CoreSpec> {
    let cores = cores_for_system(system_id);
    chosen
        .and_then(|id| cores.iter().find(|spec| spec.id == id))
        .or(cores.first())
        .copied()
}

/// The core of `system_id` whose library file has `file_stem` (name without
/// extension). Cargo puts `lib` before our own cores' names on Unix; it is ignored.
pub fn core_for_library(system_id: &str, file_stem: &str) -> Option<&'static CoreSpec> {
    let stem = file_stem.strip_prefix("lib").unwrap_or(file_stem);
    cores_for_system(system_id)
        .into_iter()
        .find(|spec| spec.library_stem == stem)
}

/// Which sticks `core` reads as analog axes when it plays `system` (desktop).
pub fn analog_sticks_for(system: &SystemSpec, core: &CoreSpec) -> AnalogSticks {
    core.analog_sticks.unwrap_or(system.analog_sticks)
}

/// The pad actions that reach `core` when it plays `system` (desktop).
pub fn pad_actions_for(system: &SystemSpec, core: &CoreSpec) -> Vec<&'static str> {
    let own = system.pad_actions.iter();
    own.chain(core.extra_pad_actions).copied().collect()
}

/// The pad actions that some core of `system` knows: what can be bound for its games,
/// whichever core plays them (desktop).
pub fn pad_actions_of_every_core(system: &SystemSpec) -> Vec<&'static str> {
    let mut actions = system.pad_actions.to_vec();
    for core in cores_for_system(system.id) {
        for action in core.extra_pad_actions {
            if !actions.contains(action) {
                actions.push(action);
            }
        }
    }
    actions
}

#[cfg(test)]
#[path = "core_specs_tests.rs"]
mod tests;
