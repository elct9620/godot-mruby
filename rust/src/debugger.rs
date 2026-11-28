//! Godot's script debugger as the game's realm stops for it: breakpoints and
//! steps are the engine's, and a stop is a debug break the language answers
//! the stack of, as GDScript breaks.

use std::cell::{Cell, RefCell};
use std::sync::{Mutex, PoisonError};

use godot::builtin::{GString, PackedStringArray, StringName, VarArray, Variant};
use godot::classes::{EngineDebugger, ScriptLanguage};
use godot::meta::ToGodot;
use godot::obj::Singleton;
use godot::sys;

use crate::realm::{self, Frame, Local, LocalValue, Location, Realm};
use crate::{language, log};

// Why a debug break stops, as GDScript words it for a breakpoint and a step.
const BREAKPOINT: &str = "Breakpoint";

thread_local! {
    // Whether this thread is stopped at a debug break.
    static STOPPED: Cell<bool> = const { Cell::new(false) };
    // The local variables of each frame of this thread's debug break,
    // nearest first.
    static LOCALS: RefCell<Vec<Vec<Local>>> = const { RefCell::new(Vec::new()) };
}

// How a stop shows a value it cannot read without running Ruby, apart from
// any value Ruby holds.
const UNREADABLE: &str = "(unreadable at a stop)";

/// `realm`, stopping its Ruby at Godot's breakpoints and steps when the game
/// runs under a debugger.
pub fn attach(mut realm: Realm) -> Realm {
    if EngineDebugger::singleton().is_active() {
        realm.attach_debugger(GodotDebugger {
            file: Mutex::default(),
            lines: LineCalls::resolve(),
        });
    }
    realm
}

/// The names and values of the local variables of the frame `level` of
/// this thread's debug break, nearest first; none while it is not stopped.
pub fn locals(level: i32) -> (PackedStringArray, VarArray) {
    LOCALS.with_borrow(|frames| {
        let locals = usize::try_from(level)
            .ok()
            .and_then(|level| frames.get(level))
            .map_or(&[][..], Vec::as_slice);
        let names = locals
            .iter()
            .map(|local| GString::from(local.name.as_str()))
            .collect();
        let values = locals
            .iter()
            .map(|local| show_value(&local.value))
            .collect();
        (names, values)
    })
}

fn show_value(value: &LocalValue) -> Variant {
    match value {
        LocalValue::Nil => Variant::nil(),
        LocalValue::Bool(boolean) => boolean.to_variant(),
        LocalValue::Integer(integer) => integer.to_variant(),
        LocalValue::Float(float) => float.to_variant(),
        LocalValue::String(string) => string.to_variant(),
        LocalValue::Symbol(name) => StringName::from(name.as_str()).to_variant(),
        LocalValue::Unreadable => UNREADABLE.to_variant(),
    }
}

/// Why this thread's debug break stopped, empty while it is not stopped.
pub fn stop_reason() -> GString {
    match STOPPED.get() {
        true => GString::from(BREAKPOINT),
        false => GString::new(),
    }
}

struct GodotDebugger {
    // The last file asked about, with the name Godot keeps its breakpoints
    // under: lines follow each other in one file far more often than not.
    file: Mutex<(String, StringName)>,
    lines: LineCalls,
}

impl realm::Debugger for GodotDebugger {
    fn is_breakpoint(&self, line: u32, file: &str) -> bool {
        let mut last = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if last.0 != file {
            *last = (file.to_owned(), StringName::from(file));
        }
        self.lines.is_breakpoint(line, &last.1)
    }

    fn lines_left(&self) -> i32 {
        self.lines.lines_left()
    }

    fn set_lines_left(&self, lines: i32) {
        EngineDebugger::singleton().set_lines_left(lines);
    }

    fn depth(&self) -> i32 {
        EngineDebugger::singleton().get_depth()
    }

    fn set_depth(&self, depth: i32) {
        EngineDebugger::singleton().set_depth(depth);
    }

    // The language answers `stack` while Godot holds the break, as it
    // answers an exception's backtrace while one is written.
    fn stop(&self, stack: &[Frame]) {
        let Some(language) = language::language() else {
            return;
        };
        let locations: Vec<Location> = stack.iter().map(|frame| frame.location.clone()).collect();
        let locals = stack.iter().map(|frame| frame.locals.clone()).collect();
        log::report_with_backtrace(&locations, || {
            STOPPED.set(true);
            let outer = LOCALS.replace(locals);
            EngineDebugger::singleton().script_debug(&language.upcast::<ScriptLanguage>());
            LOCALS.set(outer);
            STOPPED.set(false);
        });
    }

    fn poll(&self) {
        self.lines.poll();
    }
}

// The engine debugger's methods every line calls, through their method
// binds. gdext's own call checks the object is alive each time, much of
// a line's cost under the debugger, where its cached singleton already
// keeps the engine debugger alive while the extension runs.
struct LineCalls {
    get_lines_left: sys::GDExtensionMethodBindPtr,
    is_breakpoint: sys::GDExtensionMethodBindPtr,
    line_poll: sys::GDExtensionMethodBindPtr,
}

// SAFETY: a method bind is ClassDB's, unchanged while the engine runs, and
// belongs to no thread.
unsafe impl Send for LineCalls {}

impl LineCalls {
    // The binds by the hashes the 4.6 API gives them, which later engines
    // keep resolving.
    fn resolve() -> Self {
        let class = StringName::from("EngineDebugger");
        let bind = |method: &str, hash: i64| {
            let method = StringName::from(method);
            // SAFETY: the interface is initialized while the extension runs,
            // and a StringName is its own sys pointer.
            let bind = unsafe {
                sys::interface_fn!(classdb_get_method_bind)(
                    string_name_sys(&class),
                    string_name_sys(&method),
                    hash,
                )
            };
            assert!(
                !bind.is_null(),
                "EngineDebugger has no {method} of hash {hash}"
            );
            bind
        };
        Self {
            get_lines_left: bind("get_lines_left", 3905245786),
            is_breakpoint: bind("is_breakpoint", 921227809),
            line_poll: bind("line_poll", 3218959716),
        }
    }

    fn lines_left(&self) -> i32 {
        let mut lines: i64 = 0;
        // SAFETY: `get_lines_left` takes nothing and writes an int.
        unsafe { call(self.get_lines_left, &[], (&raw mut lines).cast()) };
        lines as i32
    }

    fn is_breakpoint(&self, line: u32, source: &StringName) -> bool {
        let line = i64::from(line);
        let mut is_breakpoint: sys::GDExtensionBool = 0;
        let arguments = [(&raw const line).cast(), string_name_sys(source).cast()];
        // SAFETY: `is_breakpoint` takes an int and a StringName and writes a
        // bool.
        unsafe {
            call(
                self.is_breakpoint,
                &arguments,
                (&raw mut is_breakpoint).cast(),
            )
        };
        is_breakpoint != 0
    }

    fn poll(&self) {
        // SAFETY: `line_poll` takes nothing and returns nothing.
        unsafe { call(self.line_poll, &[], std::ptr::null_mut()) };
    }
}

// Calls `bind` on the engine debugger, which the cached singleton answers
// only while it is alive.
//
// SAFETY: `arguments` and `ret` are what the method `bind` names takes and
// writes, as ptrcall lays them out.
unsafe fn call(
    bind: sys::GDExtensionMethodBindPtr,
    arguments: &[sys::GDExtensionConstTypePtr],
    ret: sys::GDExtensionTypePtr,
) {
    let engine = EngineDebugger::singleton();
    // SAFETY: as the caller promises, on a live object.
    unsafe {
        sys::interface_fn!(object_method_bind_ptrcall)(
            bind,
            engine.obj_sys(),
            arguments.as_ptr(),
            ret,
        )
    };
}

fn string_name_sys(name: &StringName) -> sys::GDExtensionConstStringNamePtr {
    std::ptr::from_ref(name).cast()
}
