//! A node's instance of a `RubyScript`, handed to Godot through the
//! extension interface directly rather than gdext's `ScriptInstance`: Godot
//! deletes an instance the moment its node's script is set, even while a
//! call into it is running, and gdext keeps the instance borrowed for the
//! whole call. Each callback here borrows the instance only until Ruby is
//! about to run, and touches nothing of it afterwards, as GDScript, C# and
//! other languages' instances do.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use godot::classes::{ClassDb, Object, Script, ScriptLanguage};
use godot::meta::conv::RawPtr;
use godot::obj::{EngineBitfield, EngineEnum};
use godot::prelude::*;
use godot::register::info::{PropertyHint, PropertyUsageFlags};
use godot::sys;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::ancestry::{Ancestry, Lineage};
use crate::bridge::{self, EngineCrossing, Owner, RubyCrossing};
use crate::header::Header;
use crate::log::{GodotLog, catch_panic};
use crate::realm::{self, Build, Key, Realm, RubyError};
use crate::snapshot::{self, Heading, Member, Property, Snapshot};

/// A node's instance of a `RubyScript`. It holds no Ruby value: the node's
/// Ruby object is built in the game's realm the first time Godot calls a
/// method its class defines, unless Ruby made the node, and the realm holds
/// it under the node's key. Nothing in it changes but its stage, an atomic,
/// and its stash, behind a mutex, so Godot may ask it from any thread.
pub struct RubyInstance {
    script: Gd<Script>,
    // Shared with the calls running Ruby, which outlive the instance when
    // Ruby takes its node's script away.
    caller: Arc<Caller>,
    // What its header and ancestry define, shared with every instance made
    // from them.
    methods: Arc<Methods>,
    // The engine class of the node itself, which is the script's engine
    // class or one descending from it, and whose properties are the
    // engine's to answer.
    class_name: StringName,
    // The language its script reports, which Godot also asks the instance for.
    language: Gd<ScriptLanguage>,
    // What the node prints as while its script says nothing about it.
    display: GString,
    // The strings the class's `_validate_property` last wrote, which Godot
    // copies once the callback returns.
    validated: Mutex<Option<(StringName, StringName, GString)>>,
}

// The script path of each node's instance, by the node: a script whose
// class is made afresh gives each of its nodes a new instance.
static OWNERS: LazyLock<Mutex<FxHashMap<InstanceId, Arc<str>>>> = LazyLock::new(Mutex::default);

/// The objects holding an instance of a Ruby script.
#[cfg(feature = "editor")]
pub fn owners() -> Vec<InstanceId> {
    OWNERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .keys()
        .copied()
        .collect()
}

/// Whether `owner` holds an instance of a Ruby script.
#[cfg(feature = "editor")]
pub fn has_instance(owner: InstanceId) -> bool {
    OWNERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains_key(&owner)
}

/// The nodes holding an instance of the script at `path`.
pub fn owners_by_path(path: &str) -> Vec<InstanceId> {
    OWNERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|(_, owned)| &***owned == path)
        .map(|(owner, _)| *owner)
        .collect()
}

/// The methods a node's class has, by the StringName Godot calls each with,
/// for every instance of one header and ancestry: worked out again whenever
/// another snapshot is published, so a call finds its method's name, and
/// whether it may await, without formatting it or walking the lineage.
#[derive(Default)]
pub struct Methods(Mutex<Option<MethodTable>>);

// The methods a lineage had in a snapshot: each one's name, and whether it
// may await.
struct MethodTable {
    snapshot: Arc<Snapshot>,
    methods: FxHashMap<StringName, (Arc<str>, bool)>,
}

impl Methods {
    // The name of `method` when the class has it, and whether it may await,
    // read from the latest snapshot and the lineage `lineage` gives.
    fn method_by_string_name<'l>(
        &self,
        method: &StringName,
        lineage: impl FnOnce() -> Lineage<'l>,
    ) -> Option<(Arc<str>, bool)> {
        let latest = snapshot::latest();
        let mut table = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let table = match &mut *table {
            Some(table) if Arc::ptr_eq(&table.snapshot, &latest) => table,
            stale => stale.insert(MethodTable::new(&lineage(), latest)),
        };
        table.methods.get(method).cloned()
    }
}

impl MethodTable {
    // Before the class's file has run, no snapshot has what its methods and
    // its modules' methods call, so each method is taken to await: the first
    // call runs the file, and the snapshot it publishes rebuilds the table.
    fn new(lineage: &Lineage, snapshot: Arc<Snapshot>) -> Self {
        let has_run = lineage.has_run(&snapshot);
        let methods = lineage
            .collect_methods(&snapshot)
            .into_iter()
            .map(|name| {
                let is_awaiting = !has_run || snapshot.is_awaiting(name);
                let method = (Arc::from(name), is_awaiting);
                (StringName::from(name), method)
            })
            .collect();
        Self { snapshot, methods }
    }
}

/// What Godot wrote to a node's properties before it had a Ruby object, in
/// the order it wrote them: a node made for a scene is given the scene's
/// values before anything builds it.
#[derive(Default)]
struct Stash(Vec<(String, Variant)>);

// SAFETY: the mutex holding it lets one thread reach it at a time, and the
// engine's values are shared across threads under gdext's
// experimental-threads.
unsafe impl Send for Stash {}

impl Stash {
    // What was written to the property `name`, if anything was.
    fn value_by_name(&self, name: &str) -> Option<Variant> {
        self.0
            .iter()
            .find(|(written, _)| written == name)
            .map(|(_, value)| value.clone())
    }

    // Keeps `value` for the property `name`, in place of what was written to
    // it before.
    fn keep(&mut self, name: &str, value: &Variant) {
        self.0.retain(|(written, _)| written != name);
        self.0.push((name.to_owned(), value.clone()));
    }
}

/// How far a node's Ruby object has come.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Stage {
    /// Not built yet: making a node runs no Ruby.
    Recorded,
    /// Built and held under the node's own key.
    Built,
    /// Its file or `initialize` raised, or the game's realm failed to open,
    /// which was reported; the node calls nothing from then on, as an
    /// engine-made object is never built again.
    Failed,
}

impl RubyInstance {
    pub fn new(
        script: Gd<Script>,
        header: Arc<Header>,
        ancestry: Arc<Ancestry>,
        methods: Arc<Methods>,
        language: Gd<ScriptLanguage>,
        owner: &Gd<Object>,
    ) -> Self {
        let path = script.get_path().to_string();
        OWNERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(owner.instance_id(), Arc::from(path.as_str()));
        Self {
            caller: Arc::new(Caller {
                path,
                owner: owner.instance_id(),
                header,
                ancestry,
                stage: AtomicU8::new(Stage::Recorded as u8),
                stash: Mutex::new(Stash::default()),
            }),
            script,
            methods,
            class_name: StringName::from(&owner.get_class()),
            language,
            display: GString::from(&owner.to_string()),
            validated: Mutex::default(),
        }
    }

    /// Hands the instance to Godot for the node it was made for, which frees
    /// it with the node or when the node's script is set.
    pub fn into_godot(self) -> RawPtr<*mut c_void> {
        let data = Box::into_raw(Box::new(self));
        // SAFETY: the interface is initialized while the extension runs;
        // `INFO` is static, and Godot hands `data` back to each callback
        // until `free` takes it.
        unsafe {
            let created = sys::interface_fn!(script_instance_create3)(&INFO, data.cast());
            RawPtr::new(created.cast::<c_void>())
        }
    }

    // Whether the node's class defines `method` or inherits it from a file,
    // whether its source writes it or its class defined it as it ran.
    fn has_method(&self, method: &str) -> bool {
        self.lineage().has_method(&snapshot::latest(), method)
    }

    // The name of `method`, which Godot calls by its StringName, and whether
    // it may await, when the node's class has it.
    fn method_by_string_name(&self, method: &StringName) -> Option<(Arc<str>, bool)> {
        self.methods
            .method_by_string_name(method, || self.lineage())
    }

    fn lineage(&self) -> Lineage<'_> {
        self.caller.lineage()
    }

    // What the node's class declared for the editor, its ancestors' included
    // and in the order each class wrote it; a file that has not run has the
    // properties its header writes and no heading.
    fn members(&self) -> Vec<Member> {
        self.lineage().collect_members(&snapshot::latest())
    }

    // The methods the node's class has, its ancestors' included: the ones
    // their sources define and the ones their classes defined as they ran.
    fn methods(&self) -> BTreeSet<String> {
        let snapshot = snapshot::latest();
        self.lineage()
            .files()
            .flat_map(|(path, header)| {
                header
                    .methods()
                    .map(str::to_owned)
                    .chain(snapshot.methods_by_path(path).iter().cloned())
            })
            .collect()
    }

    // Whether the node has no Ruby object yet, so what Godot writes has
    // nowhere to go but the instance.
    fn is_recorded(&self) -> bool {
        matches!(self.caller.current_stage(), Stage::Recorded)
    }

    // Whether the node's class exported a property of that name.
    fn has_export(&self, name: &str) -> bool {
        self.lineage()
            .property_by_name(&snapshot::latest(), name)
            .is_some()
    }

    // Whether the node's own engine class has a property of that name, which
    // is the engine's to answer even where the Ruby object holds one too. A
    // node may descend from the class its script extends, so the class asked
    // is the node's rather than the script's.
    fn has_engine_property(&self, name: &str) -> bool {
        let mut class_db = ClassDb::singleton();
        !class_db
            .class_get_property_setter(&self.class_name, name)
            .is_empty()
            || !class_db
                .class_get_property_getter(&self.class_name, name)
                .is_empty()
    }

    // What a call into Ruby needs of the instance, taken before Ruby runs.
    fn caller(&self) -> Arc<Caller> {
        Arc::clone(&self.caller)
    }
}

// Godot frees an instance with its node, on whatever thread frees the node,
// or when the node's script is set, even while a call into it runs.
impl Drop for RubyInstance {
    fn drop(&mut self) {
        OWNERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.caller.owner);
        realm::release(self.caller.key());
    }
}

/// What calls a method on a node's Ruby object: the part of the instance a
/// call into Ruby shares, so the engine may call back into the instance or
/// free it while Ruby runs.
struct Caller {
    path: String,
    owner: InstanceId,
    // The header and ancestry its script had as the instance was made, which
    // answer which methods the node's class has without entering the realm.
    header: Arc<Header>,
    ancestry: Arc<Ancestry>,
    // The Stage the node's object has reached, read on every call without a
    // lock.
    stage: AtomicU8,
    // What Godot wrote to the node's properties before it had a Ruby object,
    // waiting for the object to be built.
    stash: Mutex<Stash>,
}

impl Caller {
    fn current_stage(&self) -> Stage {
        match self.stage.load(Ordering::Acquire) {
            stage if stage == Stage::Built as u8 => Stage::Built,
            stage if stage == Stage::Failed as u8 => Stage::Failed,
            _ => Stage::Recorded,
        }
    }

    fn settle(&self, stage: Stage) {
        self.stage.store(stage as u8, Ordering::Release);
    }

    // The key the realm holds the node's object under.
    fn key(&self) -> Key {
        bridge::derive_object_key(self.owner)
    }

    // Whether building the node's object failed, so it never has one.
    fn is_failed(&self) -> bool {
        matches!(self.current_stage(), Stage::Failed)
    }

    fn lineage(&self) -> Lineage<'_> {
        Lineage::new(
            self.path.clone(),
            &self.header,
            Some(Arc::clone(&self.ancestry)),
        )
    }

    // Keeps `value` for the property `name` while the node has no object:
    // until it is built, when a class's own values are written too, or for
    // good once building it failed, so a scene saved with it keeps the value.
    fn keep(&self, name: &str, value: &Variant) {
        self.stash
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keep(name, value);
    }

    // What answers the property `name` while the node has no object: what
    // Godot wrote to it, or else the value its class exported it with.
    fn answer_from_stash(&self, name: &str) -> Option<Variant> {
        let written = self
            .stash
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .value_by_name(name);
        written.or_else(|| {
            self.lineage()
                .property_by_name(&snapshot::latest(), name)
                .map(|property| property.default_value())
        })
    }

    // The node's Ruby object, built at the first call that needs it and
    // initialized once it is held, unless Ruby made the node and built it.
    // A call arriving on the same thread while it initializes finds it held;
    // one from another thread waits for the realm until it is initialized
    // or has failed.
    // A call arriving while its file runs, before the class exists, finds
    // none and builds nothing.
    // A realm that failed to open fails the node once; any other entry
    // refused leaves it to a later call.
    fn ensure_object(&self) -> Option<Key> {
        match self.current_stage() {
            Stage::Built => return Some(self.key()),
            Stage::Failed => return None,
            Stage::Recorded => {}
        }
        let key = self.key();
        let built = realm::enter(|realm| {
            self.build_object(realm, key).inspect_err(|_| {
                realm::release(key);
                self.settle(Stage::Failed);
            })
        });
        built
            .inspect_err(|failed| {
                failed.write(&GodotLog);
                if failed.is_from_opener() {
                    self.settle(Stage::Failed);
                }
            })
            .ok()
            .flatten()
    }

    // Builds the node's object in `realm` and initializes what it made,
    // writing what Godot staged for it.
    fn build_object(&self, realm: &Realm, key: Key) -> Result<Option<Key>, RubyError> {
        let owner = [Owner(self.owner)];
        let built = realm.build(&self.path, key, c"__build__", owner)?;
        if built == Build::Pending {
            return Ok(None);
        }
        self.settle(Stage::Built);
        if built == Build::New {
            realm.send::<RubyCrossing, EngineCrossing>(key, "initialize", [])?;
        }
        self.write_stash(key);
        Ok(Some(key))
    }

    // Writes what Godot wrote to the node's properties before it had an
    // object, in the order it wrote them and after `initialize`, so a class
    // sets itself up before the scene it was made for has its say.
    fn write_stash(&self, key: Key) {
        let staged =
            std::mem::take(&mut self.stash.lock().unwrap_or_else(PoisonError::into_inner).0);
        if staged.is_empty() {
            return;
        }
        let properties = self.lineage().collect_properties(&snapshot::latest());
        for (name, value) in staged {
            let exported = properties.iter().any(|property| property.name == name);
            write(key, &name, exported, &value);
        }
    }

    // Calls `method` on the node's Ruby object; an exception is reported and
    // answers null, as a callback that returned nothing does.
    fn send(&self, method: &str, args: &[&Variant]) -> Variant {
        self.answer(args, |realm, key, args| realm.send(key, method, args))
    }

    // Calls `method` as `send` does, in a fiber of its own where it may
    // await.
    fn send_awaiting(&self, method: &str, args: &[&Variant]) -> Variant {
        self.answer(args, |realm, key, args| {
            realm.send_awaiting(key, method, args)
        })
    }

    // What `call` answers with `args` on the node's Ruby object, built first
    // when it has none.
    fn answer(
        &self,
        args: &[&Variant],
        call: impl FnOnce(&Realm, Key, SmallVec<[RubyCrossing; 4]>) -> Result<EngineCrossing, RubyError>,
    ) -> Variant {
        let Some(key) = self.ensure_object() else {
            return Variant::nil();
        };
        let args = args.iter().map(|arg| RubyCrossing(arg)).collect();
        realm::enter(|realm| call(realm, key, args))
            .map(|EngineCrossing(answer)| answer)
            .unwrap_or_else(|failed: RubyError| {
                failed.write(&GodotLog);
                Variant::nil()
            })
    }
}

// Writes `value` to the property `name` of the object `key` holds: through
// the property's setter when its class exported it, and otherwise into an
// instance variable the object wrote itself. Whether it was written is what
// Godot takes for an answer, so a refusal leaves the name to the engine.
fn write(key: Key, name: &str, exported: bool, value: &Variant) -> bool {
    let value = RubyCrossing(value);
    let written = if exported {
        let setter = format!("{name}=");
        realm::enter(|realm| realm.send::<_, EngineCrossing>(key, &setter, [value])).map(|_| true)
    } else {
        let variable = StringName::from(name).to_variant();
        realm::enter(|realm| {
            realm.send::<_, bool>(key, "__write_variable__", [RubyCrossing(&variable), value])
        })
    };
    written.unwrap_or_else(|failed: RubyError| {
        failed.write(&GodotLog);
        false
    })
}

// What the property `name` of the object `key` holds: what the property's
// getter answers when its class exported it, and otherwise an instance
// variable the object wrote itself; nothing when it wrote none.
fn read(key: Key, name: &str, exported: bool) -> Option<Variant> {
    let answered = if exported {
        realm::enter(|realm| realm.send::<RubyCrossing, EngineCrossing>(key, name, []))
            .map(|EngineCrossing(answer)| Some(answer))
    } else {
        let variable = StringName::from(name).to_variant();
        realm::enter(|realm| {
            realm.send::<_, EngineCrossing>(key, "__read_variable__", [RubyCrossing(&variable)])
        })
        .map(|EngineCrossing(answer)| (!answer.is_nil()).then(|| answer.to::<VarArray>().at(0)))
    };
    answered.unwrap_or_else(|failed: RubyError| {
        failed.write(&GodotLog);
        None
    })
}

// What a class declared as Godot reads it from an instance, a property or
// the heading the properties after it are shown under.
fn describe_member(member: &Member) -> sys::GDExtensionPropertyInfo {
    match member {
        Member::Property(property) => describe_property(property),
        Member::Heading(heading) => describe_heading(heading),
    }
}

// A heading as Godot reads it from an instance: the name it is headed with,
// the prefix it takes properties by, and the usage saying which kind it is.
fn describe_heading(heading: &Heading) -> sys::GDExtensionPropertyInfo {
    sys::GDExtensionPropertyInfo {
        type_: VariantType::NIL.ord() as sys::GDExtensionVariantType,
        name: into_raw(StringName::from(heading.name())),
        class_name: into_raw(StringName::default()),
        hint: PropertyHint::NONE.ord() as u32,
        hint_string: into_raw(GString::from(heading.hint_string())),
        usage: heading.usage().ord() as u32,
    }
}

// An exported property as Godot reads it from an instance: the strings it
// points at are the array's own, taken back when Godot hands the array to
// `free_property_list`.
fn describe_property(property: &Property) -> sys::GDExtensionPropertyInfo {
    sys::GDExtensionPropertyInfo {
        type_: property.kind.ord() as sys::GDExtensionVariantType,
        name: into_raw(StringName::from(&property.name)),
        class_name: into_raw(StringName::default()),
        hint: property.hint.ord() as u32,
        hint_string: into_raw(GString::from(&property.hint_string)),
        usage: property.usage().ord() as u32,
    }
}

// A property the class's `_get_property_list` lists as Godot describes one,
// a dictionary of its name, type, class name, hint, hint string and usage.
fn describe_listed(info: &Variant) -> Option<sys::GDExtensionPropertyInfo> {
    let info = info.try_to::<VarDictionary>().ok()?;
    let read = |key: &str| info.get(key).unwrap_or_default();
    let read_int = |key: &str, default: i64| read(key).try_to::<i64>().unwrap_or(default);
    Some(sys::GDExtensionPropertyInfo {
        type_: read_int("type", 0) as sys::GDExtensionVariantType,
        name: into_raw(StringName::from(&read("name").to_string())),
        class_name: into_raw(StringName::from(&read("class_name").to_string())),
        hint: read_int("hint", 0) as u32,
        hint_string: into_raw(GString::from(&read("hint_string").to_string())),
        usage: read_int("usage", PropertyUsageFlags::DEFAULT.ord() as i64) as u32,
    })
}

// A method as Godot reads it from an instance: its name, which is all a Ruby
// class says about it, and an answer of any type, as an untyped GDScript
// method's is.
fn describe_method(name: &str) -> sys::GDExtensionMethodInfo {
    sys::GDExtensionMethodInfo {
        name: into_raw(StringName::from(name)),
        return_value: describe_answer(),
        flags: sys::GDEXTENSION_METHOD_FLAG_NORMAL as u32,
        id: 0,
        argument_count: 0,
        arguments: std::ptr::null_mut(),
        default_argument_count: 0,
        default_arguments: std::ptr::null_mut(),
    }
}

// What a method answers, of any type, since a Ruby method says nothing of
// what it returns.
fn describe_answer() -> sys::GDExtensionPropertyInfo {
    sys::GDExtensionPropertyInfo {
        type_: VariantType::NIL.ord() as sys::GDExtensionVariantType,
        name: into_raw(StringName::default()),
        class_name: into_raw(StringName::default()),
        hint: PropertyHint::NONE.ord() as u32,
        hint_string: into_raw(GString::default()),
        usage: PropertyUsageFlags::NIL_IS_VARIANT.ord() as u32,
    }
}

// Whether a name is the engine's rather than the node's class's: a property
// its engine class has is the engine's, whatever the Ruby object holds under
// that name, and so is a name Godot spells with a slash, as metadata and
// property groups are.
fn is_engines_own(instance: &RubyInstance, name: &str) -> bool {
    instance.has_engine_property(name) || name.contains('/')
}

// A string the array holds for Godot to read until it hands the array back,
// as the pointer the engine's property info keeps it under.
fn into_raw<T, P>(string: T) -> *mut P {
    Box::into_raw(Box::new(string)).cast::<P>()
}

// SAFETY: `string` is what `into_raw` made for this array, taken back once.
unsafe fn drop_raw<T, P>(string: *mut P) {
    drop(unsafe { Box::from_raw(string.cast::<T>()) });
}

// What Godot calls on a Ruby instance. A callback not given leaves Godot's
// default: no fallback, and the property state Godot gathers from the
// property list and `get`.
static INFO: sys::GDExtensionScriptInstanceInfo3 = sys::GDExtensionScriptInstanceInfo3 {
    set_func: Some(set),
    get_func: Some(get),
    get_property_list_func: Some(get_property_list),
    free_property_list_func: Some(free_property_list),
    get_class_category_func: Some(get_class_category),
    property_can_revert_func: Some(property_can_revert),
    property_get_revert_func: Some(property_get_revert),
    get_owner_func: None,
    get_property_state_func: None,
    get_method_list_func: Some(get_method_list),
    free_method_list_func: Some(free_method_list),
    get_property_type_func: None,
    validate_property_func: Some(validate_property),
    has_method_func: Some(has_method),
    get_method_argument_count_func: None,
    call_func: Some(call),
    notification_func: Some(notification),
    to_string_func: Some(to_string),
    refcount_incremented_func: Some(refcount_incremented),
    refcount_decremented_func: Some(refcount_decremented),
    get_script_func: Some(get_script),
    is_placeholder_func: None,
    set_fallback_func: None,
    get_fallback_func: None,
    get_language_func: Some(get_language),
    free_func: Some(free),
};

// Lends `body` the instance Godot hands a callback, which callbacks on
// several threads share: its stage is an atomic and its stash behind a
// mutex. Ruby may have Godot free the instance, so `body` runs no Ruby, and
// what it answers cannot borrow the instance past it.
//
// SAFETY: `data` is what `into_godot` handed Godot and not yet freed.
unsafe fn borrow_instance<R>(
    data: sys::GDExtensionScriptInstanceDataPtr,
    body: impl FnOnce(&RubyInstance) -> R,
) -> R {
    body(unsafe { &*data.cast::<RubyInstance>() })
}

// What a callback reading or writing a property of the node's class takes
// from the instance before Ruby runs.
struct PropertyReach {
    caller: Arc<Caller>,
    // Whether the class exported the property.
    exported: bool,
    // Whether the value waits with the instance for the object to be built.
    is_deferred: bool,
}

// What reaching the property `name` of the instance `data` stands for takes,
// or none when the engine's own property answers it.
//
// SAFETY: as `borrow_instance` requires.
unsafe fn reach_property(
    data: sys::GDExtensionScriptInstanceDataPtr,
    name: &str,
) -> Option<PropertyReach> {
    // SAFETY: as the caller promises.
    unsafe {
        borrow_instance(data, |instance| {
            let exported = instance.has_export(name);
            if !exported && is_engines_own(instance, name) {
                return None;
            }
            Some(PropertyReach {
                caller: instance.caller(),
                exported,
                is_deferred: instance.is_recorded() && !realm::is_inside(),
            })
        })
    }
}

// SAFETY: `method` is a StringName Godot hands for the call, which
// `StringName` lays out as.
unsafe fn read_string_name(method: sys::GDExtensionConstStringNamePtr) -> String {
    unsafe { &*method.cast::<StringName>() }.to_string()
}

// A property of the node's class is its Ruby object's to answer, so a
// thread inside the realm has the object built as a call builds it, and one
// outside leaves the value with the instance rather than waiting for the
// realm: the object is given it once something builds it. A node whose
// object failed to build keeps what is written to it, as a GDScript tool
// keeps its members after an error, so saving its scene loses nothing.
unsafe extern "C" fn set(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: sys::GDExtensionConstStringNamePtr,
    value: sys::GDExtensionConstVariantPtr,
) -> sys::GDExtensionBool {
    catch_panic("set", sys::GDExtensionBool::from(false), || {
        // SAFETY: the property name lives for the call.
        let name = unsafe { read_string_name(property) };
        // SAFETY: Godot hands a live variant for the call.
        let value = unsafe { &*value.cast::<Variant>() };
        // SAFETY: Godot hands a live instance.
        let Some(PropertyReach {
            caller,
            exported,
            is_deferred,
        }) = (unsafe { reach_property(data, &name) })
        else {
            // SAFETY: Godot hands a live instance.
            return sys::GDExtensionBool::from(unsafe { ask_set(data, &name, value) });
        };
        let key = if is_deferred {
            None
        } else {
            caller.ensure_object()
        };
        let is_written = match key {
            Some(key) if exported => write(key, &name, true, value),
            // SAFETY: Godot hands a live instance.
            Some(key) => write(key, &name, false, value) || unsafe { ask_set(data, &name, value) },
            None if is_deferred || caller.is_failed() => {
                caller.keep(&name, value);
                true
            }
            None => false,
        };
        sys::GDExtensionBool::from(is_written)
    })
}

unsafe extern "C" fn get(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: sys::GDExtensionConstStringNamePtr,
    answer: sys::GDExtensionVariantPtr,
) -> sys::GDExtensionBool {
    catch_panic("get", sys::GDExtensionBool::from(false), || {
        // SAFETY: the property name lives for the call.
        let name = unsafe { read_string_name(property) };
        // SAFETY: Godot hands a live instance.
        let Some(PropertyReach {
            caller,
            exported,
            is_deferred,
        }) = (unsafe { reach_property(data, &name) })
        else {
            // SAFETY: Godot hands a live instance.
            let asked =
                unsafe { ask_virtual(data, &GET, &[&StringName::from(&name).to_variant()]) };
            let Some(value) = asked else {
                return sys::GDExtensionBool::from(false);
            };
            // SAFETY: Godot hands a variant of its own to write the answer into.
            unsafe { *answer.cast::<Variant>() = value };
            return sys::GDExtensionBool::from(true);
        };
        let key = if is_deferred {
            None
        } else {
            caller.ensure_object()
        };
        let value = match key {
            Some(key) => read(key, &name, exported),
            None if is_deferred || caller.is_failed() => caller.answer_from_stash(&name),
            None => None,
        };
        let Some(value) = value.or_else(|| unsafe {
            ask_virtual(data, &GET, &[&StringName::from(&name).to_variant()])
        }) else {
            return sys::GDExtensionBool::from(false);
        };
        // SAFETY: Godot hands a variant of its own to write the answer into.
        unsafe { *answer.cast::<Variant>() = value };
        sys::GDExtensionBool::from(true)
    })
}

// The properties of the node's class, as the array Godot reads and hands
// back to `free_property_list`. Its class has them once its file has run, so
// a node whose file has not run yet has none.
// Godot heads an instance's properties with its script's own category when
// the instance names none; the list carries one for every class in the
// chain, so it is answered with none of its own.
unsafe extern "C" fn get_class_category(
    _data: sys::GDExtensionScriptInstanceDataPtr,
    _category: *mut sys::GDExtensionPropertyInfo,
) -> sys::GDExtensionBool {
    sys::GDExtensionBool::from(false)
}

unsafe extern "C" fn get_property_list(
    data: sys::GDExtensionScriptInstanceDataPtr,
    count: *mut u32,
) -> *const sys::GDExtensionPropertyInfo {
    let infos: Box<[sys::GDExtensionPropertyInfo]> =
        catch_panic("get_property_list", Box::default(), || {
            // SAFETY: Godot hands a live instance.
            let members = unsafe { borrow_instance(data, RubyInstance::members) };
            // SAFETY: Godot hands a live instance.
            let listed = unsafe { ask_virtual(data, &GET_PROPERTY_LIST, &[]) }
                .and_then(|listed| listed.try_to::<VarArray>().ok())
                .unwrap_or_default();
            members
                .iter()
                .map(describe_member)
                .chain(
                    listed
                        .iter_shared()
                        .filter_map(|info| describe_listed(&info)),
                )
                .collect()
        });
    // SAFETY: Godot hands a count to fill.
    unsafe { *count = infos.len() as u32 };
    Box::into_raw(infos).cast::<sys::GDExtensionPropertyInfo>()
}

unsafe extern "C" fn free_property_list(
    _data: sys::GDExtensionScriptInstanceDataPtr,
    list: *const sys::GDExtensionPropertyInfo,
    count: u32,
) {
    // SAFETY: Godot hands back what `get_property_list` made, once, with the
    // count it was given.
    let infos = unsafe {
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            list.cast_mut(),
            count as usize,
        ))
    };
    for info in &infos {
        // SAFETY: each string is what `describe_property` made for this array.
        unsafe {
            drop_raw::<StringName, _>(info.name);
            drop_raw::<StringName, _>(info.class_name);
            drop_raw::<GString, _>(info.hint_string);
        }
    }
}

unsafe extern "C" fn get_method_list(
    data: sys::GDExtensionScriptInstanceDataPtr,
    count: *mut u32,
) -> *const sys::GDExtensionMethodInfo {
    let infos: Box<[sys::GDExtensionMethodInfo]> =
        catch_panic("get_method_list", Box::default(), || {
            // SAFETY: Godot hands a live instance.
            let methods = unsafe { borrow_instance(data, RubyInstance::methods) };
            methods
                .iter()
                .map(|method| describe_method(method.as_str()))
                .collect()
        });
    // SAFETY: Godot hands a count to fill.
    unsafe { *count = infos.len() as u32 };
    Box::into_raw(infos).cast::<sys::GDExtensionMethodInfo>()
}

unsafe extern "C" fn free_method_list(
    _data: sys::GDExtensionScriptInstanceDataPtr,
    list: *const sys::GDExtensionMethodInfo,
    count: u32,
) {
    // SAFETY: Godot hands back what `get_method_list` made, once, with the
    // count it was given.
    let infos = unsafe {
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            list.cast_mut(),
            count as usize,
        ))
    };
    for info in &infos {
        // SAFETY: each string is what `describe_method` made for this array.
        unsafe {
            drop_raw::<StringName, _>(info.name);
            drop_raw::<StringName, _>(info.return_value.name);
            drop_raw::<StringName, _>(info.return_value.class_name);
            drop_raw::<GString, _>(info.return_value.hint_string);
        }
    }
}

unsafe extern "C" fn has_method(
    data: sys::GDExtensionScriptInstanceDataPtr,
    method: sys::GDExtensionConstStringNamePtr,
) -> sys::GDExtensionBool {
    catch_panic("has_method", sys::GDExtensionBool::from(false), || {
        // SAFETY: Godot hands a method name living for the call.
        let method = unsafe { &*method.cast::<StringName>() };
        // SAFETY: Godot hands a live instance.
        let has_method =
            unsafe { borrow_instance(data, |instance| instance.method_by_string_name(method)) }
                .is_some();
        sys::GDExtensionBool::from(has_method)
    })
}

// Whether the property can be reverted, as the class's own
// `_property_can_revert` answers with true, as a GDScript's does; the
// default an exported property reverts to is the script's to answer.
unsafe extern "C" fn property_can_revert(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: sys::GDExtensionConstStringNamePtr,
) -> sys::GDExtensionBool {
    catch_panic(
        "property_can_revert",
        sys::GDExtensionBool::from(false),
        || {
            // SAFETY: the property name lives for the call, and the instance until
            // Ruby runs.
            let answer = unsafe { ask_revert(data, property, "_property_can_revert") };
            sys::GDExtensionBool::from(answer.try_to::<bool>().unwrap_or(false))
        },
    )
}

// The value the property reverts to, as the class's own
// `_property_get_revert` answers with anything but nil, as a GDScript's does.
unsafe extern "C" fn property_get_revert(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: sys::GDExtensionConstStringNamePtr,
    reverted: sys::GDExtensionVariantPtr,
) -> sys::GDExtensionBool {
    catch_panic(
        "property_get_revert",
        sys::GDExtensionBool::from(false),
        || {
            // SAFETY: the property name lives for the call, and the instance until
            // Ruby runs.
            let answer = unsafe { ask_revert(data, property, "_property_get_revert") };
            if answer.is_nil() {
                return sys::GDExtensionBool::from(false);
            }
            // SAFETY: Godot hands an initialized variant of its own to fill.
            unsafe { *reverted.cast::<Variant>() = answer };
            sys::GDExtensionBool::from(true)
        },
    )
}

// What the class's `method` answers for the property, or nil when the class
// does not define it.
//
// SAFETY: `property` lives for the call, and the instance until Ruby runs.
unsafe fn ask_revert(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: sys::GDExtensionConstStringNamePtr,
    method: &str,
) -> Variant {
    // SAFETY: as the caller promises.
    let property = StringName::from(&unsafe { read_string_name(property) });
    // SAFETY: as the caller promises.
    let caller = unsafe {
        borrow_instance(data, |instance| {
            instance.has_method(method).then(|| instance.caller())
        })
    };
    caller.map_or_else(Variant::nil, |caller| {
        caller.send(method, &[&property.to_variant()])
    })
}

unsafe extern "C" fn call(
    data: sys::GDExtensionScriptInstanceDataPtr,
    method: sys::GDExtensionConstStringNamePtr,
    args: *const sys::GDExtensionConstVariantPtr,
    count: sys::GDExtensionInt,
    answer: sys::GDExtensionVariantPtr,
    error: *mut sys::GDExtensionCallError,
) {
    let returned = catch_panic("call", false, || {
        // SAFETY: Godot hands a method name living for the call.
        let method = unsafe { &*method.cast::<StringName>() };
        // SAFETY: Godot hands a live instance.
        let found = unsafe {
            borrow_instance(data, |instance| {
                let (method, is_awaiting) = instance.method_by_string_name(method)?;
                Some((method, is_awaiting, instance.caller()))
            })
        };
        let args: &[&Variant] = if args.is_null() {
            &[]
        } else {
            // SAFETY: Godot hands `count` live variants, which `Variant` lays out
            // as, alive for the call.
            unsafe { std::slice::from_raw_parts(args.cast::<&Variant>(), count as usize) }
        };
        let Some((method, is_awaiting, caller)) = found else {
            // A method the class defines on `self` answers a call on its
            // object, as a GDScript's static function does on an instance:
            // the script's own instance runs it.
            let name = method.to_string();
            // SAFETY: Godot hands a live instance.
            let script = unsafe {
                borrow_instance(data, |instance| {
                    instance
                        .lineage()
                        .has_class_method(&name)
                        .then(|| instance.script.clone())
                })
            };
            let answered = script.map(|mut script| {
                let args: VarArray = args.iter().map(|arg| (*arg).clone()).collect();
                script.callv(method, &args)
            });
            // SAFETY: Godot hands an initialized variant and an error to fill.
            unsafe {
                match answered {
                    Some(answered) => {
                        *answer.cast::<Variant>() = answered;
                        (*error).error = sys::GDEXTENSION_CALL_OK;
                    }
                    None => (*error).error = sys::GDEXTENSION_CALL_ERROR_INVALID_METHOD,
                }
            }
            return true;
        };
        // A method that may wait runs in a fiber of its own, which the signal
        // it waits for resumes; while it waits, Godot gets a signal emitted
        // once it ends, as it gets a GDScript coroutine's state.
        let answered = if is_awaiting {
            caller.send_awaiting(&method, args)
        } else {
            caller.send(&method, args)
        };
        // SAFETY: Godot hands an initialized variant and an error to fill, both
        // its own, so they outlive the instance.
        unsafe {
            *answer.cast::<Variant>() = answered;
            (*error).error = sys::GDEXTENSION_CALL_OK;
        }
        true
    });
    if !returned {
        // SAFETY: Godot hands an error to fill, its own.
        unsafe { (*error).error = sys::GDEXTENSION_CALL_OK };
    }
}

// The name Godot forwards every notification to a script by.
static NOTIFICATION: LazyLock<StringName> = LazyLock::new(|| StringName::from("_notification"));
// The methods a class defines to answer for properties Godot does not find
// among its members, as a GDScript's virtuals do, and to print as.
static GET: LazyLock<StringName> = LazyLock::new(|| StringName::from("_get"));
static SET: LazyLock<StringName> = LazyLock::new(|| StringName::from("_set"));
static GET_PROPERTY_LIST: LazyLock<StringName> =
    LazyLock::new(|| StringName::from("_get_property_list"));
static VALIDATE_PROPERTY: LazyLock<StringName> =
    LazyLock::new(|| StringName::from("_validate_property"));
static TO_S: LazyLock<StringName> = LazyLock::new(|| StringName::from("to_s"));

// What calls `method` on the node's object, when its class defines it and
// Ruby may run for it now: a node with no object yet, asked on a thread
// outside the realm, leaves Ruby to a later call.
//
// SAFETY: Godot hands a live instance.
unsafe fn find_caller(
    data: sys::GDExtensionScriptInstanceDataPtr,
    method: &StringName,
) -> Option<Arc<Caller>> {
    unsafe {
        borrow_instance(data, |instance| {
            let may_run = !instance.is_recorded() || realm::is_inside();
            (may_run && instance.method_by_string_name(method).is_some()).then(|| instance.caller())
        })
    }
}

// What the node's class answers `method` with when it defines it, or none
// when it answers nil, as a GDScript virtual's null answers nothing.
//
// SAFETY: Godot hands a live instance.
unsafe fn ask_virtual(
    data: sys::GDExtensionScriptInstanceDataPtr,
    method: &StringName,
    args: &[&Variant],
) -> Option<Variant> {
    let caller = unsafe { find_caller(data, method) }?;
    let answer = caller.send(&method.to_string(), args);
    (!answer.is_nil()).then_some(answer)
}

// Whether the node's class took `value` for the property `name` through
// `_set`, which answers true when it did.
//
// SAFETY: Godot hands a live instance.
unsafe fn ask_set(
    data: sys::GDExtensionScriptInstanceDataPtr,
    name: &str,
    value: &Variant,
) -> bool {
    unsafe { ask_virtual(data, &SET, &[&StringName::from(name).to_variant(), value]) }
        .is_some_and(|taken| taken.try_to::<bool>().unwrap_or(false))
}

// Godot lets a class change how each property is shown as it lists them:
// the class's `_validate_property` is given the property as a dictionary,
// changes it in place, and Godot reads it back.
unsafe extern "C" fn validate_property(
    data: sys::GDExtensionScriptInstanceDataPtr,
    property: *mut sys::GDExtensionPropertyInfo,
) -> sys::GDExtensionBool {
    catch_panic(
        "validate_property",
        sys::GDExtensionBool::from(false),
        || {
            // SAFETY: Godot hands a live instance.
            let Some(caller) = (unsafe { find_caller(data, &VALIDATE_PROPERTY) }) else {
                return sys::GDExtensionBool::from(false);
            };
            // SAFETY: Godot hands a property whose strings live for the call.
            let info = unsafe { &mut *property };
            let described = unsafe { describe_info(info) };
            caller.send("_validate_property", &[&described.to_variant()]);
            let read = |key: &str| described.get(key).unwrap_or_default();
            let read_int = |key: &str| read(key).try_to::<i64>().unwrap_or(0);
            info.type_ = read_int("type") as sys::GDExtensionVariantType;
            info.hint = read_int("hint") as u32;
            info.usage = read_int("usage") as u32;
            let strings = (
                StringName::from(&read("name").to_string()),
                StringName::from(&read("class_name").to_string()),
                GString::from(&read("hint_string").to_string()),
            );
            // SAFETY: Godot hands a live instance, which keeps the strings
            // until the next validation, after Godot has copied them.
            unsafe {
                borrow_instance(data, |instance| {
                    let mut validated = instance
                        .validated
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let (name, class_name, hint_string) = validated.insert(strings);
                    info.name = name.string_sys().cast_mut();
                    info.class_name = class_name.string_sys().cast_mut();
                    info.hint_string = hint_string.string_sys().cast_mut();
                });
            }
            sys::GDExtensionBool::from(true)
        },
    )
}

// A property Godot hands as the dictionary GDScript gives `_validate_property`.
//
// SAFETY: the property's strings are live.
unsafe fn describe_info(info: &sys::GDExtensionPropertyInfo) -> VarDictionary {
    let (name, class_name, hint_string) = unsafe {
        (
            (*info.name.cast::<StringName>()).clone(),
            (*info.class_name.cast::<StringName>()).clone(),
            (*info.hint_string.cast::<GString>()).clone(),
        )
    };
    let mut described = VarDictionary::new();
    described.set("name", &name.to_variant());
    described.set("class_name", &class_name.to_variant());
    described.set("type", &(info.type_ as i64).to_variant());
    described.set("hint", &(info.hint as i64).to_variant());
    described.set("hint_string", &hint_string.to_variant());
    described.set("usage", &(info.usage as i64).to_variant());
    described
}

unsafe extern "C" fn notification(
    data: sys::GDExtensionScriptInstanceDataPtr,
    what: i32,
    _reversed: sys::GDExtensionBool,
) {
    catch_panic("notification", (), || {
        // SAFETY: Godot hands a live instance.
        let caller = unsafe {
            borrow_instance(data, |instance| {
                instance
                    .method_by_string_name(&NOTIFICATION)
                    .map(|_| instance.caller())
            })
        };
        if let Some(caller) = caller
            && !realm::is_collected(caller.key())
        {
            caller.send("_notification", &[&what.to_variant()]);
        }
    })
}

unsafe extern "C" fn to_string(
    data: sys::GDExtensionScriptInstanceDataPtr,
    valid: *mut sys::GDExtensionBool,
    out: sys::GDExtensionStringPtr,
) {
    catch_panic("to_string", (), || {
        // A class defining `to_s` prints as it answers, as a GDScript's
        // `_to_string` does; any other prints as its node did as it was made.
        // SAFETY: Godot hands a live instance.
        let printed = unsafe { find_caller(data, &TO_S) }
            .map(|caller| GString::from(&caller.send("to_s", &[]).to_string()));
        // SAFETY: Godot hands a live instance, an initialized String, which
        // `GString` lays out as, and a flag.
        unsafe {
            *out.cast::<GString>() = printed
                .unwrap_or_else(|| borrow_instance(data, |instance| instance.display.clone()));
            *valid = sys::GDExtensionBool::from(true);
        }
    })
}

// Godot tells a reference-counted object's instance when its count reaches
// one or two. Its Ruby object, if the realm holds one, holds one reference,
// so more than one means the engine holds it too, and the realm holds the
// Ruby object firmly.
unsafe extern "C" fn refcount_incremented(data: sys::GDExtensionScriptInstanceDataPtr) {
    catch_panic("refcount_incremented", (), || {
        // SAFETY: Godot hands a live instance.
        let caller = unsafe { borrow_instance(data, RubyInstance::caller) };
        if read_reference_count(caller.owner).is_some_and(|count| count > 1) {
            realm::tighten(caller.key());
        }
    })
}

// When the count falls back to one, only the Ruby object holds it, so the
// realm holds that loosely and the collector may free both once Ruby no
// longer reaches it. The object may be freed once nothing refers to it.
unsafe extern "C" fn refcount_decremented(
    data: sys::GDExtensionScriptInstanceDataPtr,
) -> sys::GDExtensionBool {
    catch_panic("refcount_decremented", (), || {
        // SAFETY: Godot hands a live instance.
        let caller = unsafe { borrow_instance(data, RubyInstance::caller) };
        if read_reference_count(caller.owner) == Some(1) {
            realm::loosen(caller.key());
        }
    });
    sys::GDExtensionBool::from(true)
}

// The count of the reference-counted object `owner`, read through its
// pointer: taking a reference to read it would call back into its instance.
fn read_reference_count(owner: InstanceId) -> Option<i64> {
    // RefCounted.get_reference_count, as the 4.6 API hashes it.
    const HASH: i64 = 3_905_245_786;
    static BIND: LazyLock<usize> = LazyLock::new(|| {
        let (class, method) = (
            StringName::from("RefCounted"),
            StringName::from("get_reference_count"),
        );
        // SAFETY: the interface is initialized while the extension runs, and
        // the names live for the call.
        unsafe {
            sys::interface_fn!(classdb_get_method_bind)(
                class.string_sys(),
                method.string_sys(),
                HASH,
            ) as usize
        }
    });
    if !owner.is_ref_counted() || *BIND == 0 {
        return None;
    }
    // SAFETY: the bind takes no argument and writes an int; the object is
    // looked up without a reference and is live while its instance is.
    unsafe {
        let object = sys::interface_fn!(object_get_instance_from_id)(owner.to_i64() as u64);
        if object.is_null() {
            return None;
        }
        let mut count: i64 = 0;
        sys::interface_fn!(object_method_bind_ptrcall)(
            *BIND as sys::GDExtensionMethodBindPtr,
            object,
            std::ptr::null(),
            (&raw mut count).cast(),
        );
        Some(count)
    }
}

unsafe extern "C" fn get_script(
    data: sys::GDExtensionScriptInstanceDataPtr,
) -> sys::GDExtensionObjectPtr {
    // SAFETY: Godot hands a live instance, and takes its own reference.
    unsafe { borrow_instance(data, |instance| instance.script.obj_sys()) }
}

unsafe extern "C" fn get_language(
    data: sys::GDExtensionScriptInstanceDataPtr,
) -> sys::GDExtensionScriptLanguagePtr {
    // SAFETY: Godot hands a live instance.
    unsafe { borrow_instance(data, |instance| instance.language.obj_sys().cast()) }
}

unsafe extern "C" fn free(data: sys::GDExtensionScriptInstanceDataPtr) {
    // SAFETY: Godot frees an instance once, handing back what `into_godot`
    // boxed; a call still running holds only its `Caller`.
    drop(unsafe { Box::from_raw(data.cast::<RubyInstance>()) });
}
