//! The signals Ruby connected its blocks to in the editor, which are
//! disconnected before the extension reloads, as godot-rust disconnects
//! the callables its own `connect` made: a block's Callable runs the old
//! library's code. Only the object and the signal are kept, so a
//! connection that ends lets its block go.

use std::sync::{Mutex, PoisonError};

use godot::builtin::{Callable, Signal, StringName, Variant};
use godot::classes::Object;
use godot::obj::{Gd, InstanceId};

// The objects and signals a Ruby block was connected to.
static CONNECTED: Mutex<Vec<(InstanceId, StringName)>> = Mutex::new(Vec::new());

/// Keeps the signal `signal` of the object `source` when `callable` is a
/// Callable this extension made, forgetting the signals of objects freed
/// since.
pub fn keep(source: InstanceId, signal: StringName, callable: &Variant) {
    if !callable
        .try_to::<Callable>()
        .is_ok_and(|callable| callable.is_rust_callable())
    {
        return;
    }
    let mut connected = CONNECTED.lock().unwrap_or_else(PoisonError::into_inner);
    connected.retain(|(id, _)| id.lookup_validity());
    if !connected.contains(&(source, signal.clone())) {
        connected.push((source, signal));
    }
}

/// Keeps the signal a `Godot::Signal`'s `connect` was given `callable` for.
pub fn keep_signal(signal: &Variant, callable: &Variant) {
    let Ok(signal) = signal.try_to::<Signal>() else {
        return;
    };
    if let Some(source) = signal.object_id() {
        keep(source, signal.name(), callable);
    }
}

/// Disconnects every Callable this extension made from the signals kept.
pub fn disconnect_blocks() {
    let connected = std::mem::take(&mut *CONNECTED.lock().unwrap_or_else(PoisonError::into_inner));
    for (id, signal) in connected {
        let Ok(mut source) = Gd::<Object>::try_from_instance_id(id) else {
            continue;
        };
        for connection in source.get_signal_connection_list(&signal).iter_shared() {
            let Some(callable) = connection
                .get("callable")
                .and_then(|callable| callable.try_to::<Callable>().ok())
            else {
                continue;
            };
            if callable.is_rust_callable() {
                source.disconnect(&signal, &callable);
            }
        }
    }
}
