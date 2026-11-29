//! What carries the objects of Ruby scripts across the extension reloading in
//! the editor. Nothing of the library outlives the reload, so before it goes
//! each object's script is taken away, with what its script variables held
//! kept in the engine; once the new library's scripts are back, each object
//! is given its script again, as GDScript's reload does, and an object
//! given an instance is told the extension reloaded, as Godot tells the
//! objects of an extension's own classes.

use std::sync::atomic::{AtomicBool, Ordering};

use godot::classes::notify::ObjectNotification;
use godot::classes::{Engine, Object, Script};
use godot::prelude::*;

use super::editor::placeholder_owners;
use super::{RubyScript, ScriptVariables, detach, reattach};
use crate::instance;

// The engine's metadata holding the objects detached while the library is
// replaced, each as its id, its script and its variables.
const DETACHED: &str = "_godot_mruby_detached";

// Whether the library was loaded as the extension reloaded, which the first
// frame after finishes.
static IS_RELOADED: AtomicBool = AtomicBool::new(false);

/// Whether the library is loading or unloading as the extension reloads,
/// the only time either finds a main loop running: Godot makes it after
/// loading the extension at startup and frees it before unloading it at
/// quit.
pub fn is_reloading() -> bool {
    Engine::singleton().get_main_loop().is_some()
}

/// Takes the script away from every object holding an instance or a
/// placeholder of a Ruby script, keeping each one's script and variables in
/// the engine for the library loaded next.
pub fn detach_scripts() {
    let mut detached = VarArray::new();
    for id in instance::owners().into_iter().chain(placeholder_owners()) {
        let Ok(mut owner) = Gd::<Object>::try_from_instance_id(id) else {
            continue;
        };
        let script = owner.get_script().to_variant();
        let variables: VarDictionary = detach(&mut owner)
            .into_iter()
            .map(|(name, value)| (name.to_variant(), value))
            .collect();
        detached.push(&varray![id.to_i64(), &script, &variables.to_variant()].to_variant());
    }
    if !detached.is_empty() {
        Engine::singleton().set_meta(DETACHED, &detached.to_variant());
    }
}

/// Notes whether the library is being loaded as the extension reloads.
pub fn note_reload() {
    IS_RELOADED.store(is_reloading(), Ordering::Relaxed);
}

/// Once the extension reloaded, reads every Ruby script's source again,
/// which the scripts Godot made anew lack, then gives each object detached
/// its script again, with what its variables held, and tells the ones given
/// an instance; the extension calls it every frame.
pub fn reattach_scripts() {
    if !IS_RELOADED.swap(false, Ordering::Relaxed) {
        return;
    }
    RubyScript::reload_all_from_disk();
    let mut engine = Engine::singleton();
    if !engine.has_meta(DETACHED) {
        return;
    }
    let detached = engine.get_meta(DETACHED).to::<VarArray>();
    engine.remove_meta(DETACHED);
    for entry in detached.iter_shared() {
        let entry = entry.to::<VarArray>();
        let id = InstanceId::from_i64(entry.at(0).to());
        let Ok(mut owner) = Gd::<Object>::try_from_instance_id(id) else {
            continue;
        };
        let Ok(script) = entry.at(1).try_to::<Gd<Script>>() else {
            continue;
        };
        let variables: ScriptVariables = entry
            .at(2)
            .to::<VarDictionary>()
            .iter_shared()
            .map(|(name, value)| (name.to::<StringName>(), value))
            .collect();
        if reattach(&mut owner, &script, variables).is_ok() && instance::has_instance(id) {
            owner.notify(ObjectNotification::EXTENSION_RELOADED);
        }
    }
}
