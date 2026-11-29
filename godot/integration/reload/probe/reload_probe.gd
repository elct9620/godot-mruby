@tool
extends EditorPlugin

# Gives a tool script's node and a placeholder values, reloads the extension
# under them, and prints what each holds and answers after, and how many
# connections the blocks the node's script connected left; then has the
# placeholder's script export another property, and prints whether the
# placeholder lists it. It reloads while the editor scans files it has not
# seen, asking the language about each on another thread, as the editor
# reloads after its scan begins when it regains focus; on Windows, which
# unloads the old library while that thread may still return through it,
# it reloads once the editor is not scanning. A GDScript drives it,
# since a Ruby probe would be reloaded with the extension, and it ends the
# editor once it has printed all and the scan is over.

const EXTENSION := "res://addons/godot_mruby/godot_mruby.gdextension"
const EMBER := "res://integration/reload/probe/ember.rb"
const HEARTH := "res://integration/reload/probe/hearth.rb"
const SCAN_FRAME := 30
const SCANNED := "res://integration/reload/probe/scanned"
const SCANNED_FILES := 3000
const LOOK_FRAMES := 10
const RELIST_FRAMES := 15

var _frames := 0
var _reload_frame := 0
var _is_reload_prepared := false
var _ember: Node2D
var _hearth: Node2D


func _enter_tree() -> void:
	_ember = _node_of(EMBER)
	_ember.set("glow", 9)
	_hearth = _node_of(HEARTH)
	_hearth.set("warmth", 4)


func _process(_delta: float) -> void:
	_frames += 1
	if _frames < SCAN_FRAME:
		return
	if not _is_reload_prepared:
		_is_reload_prepared = _prepare_reload()
	elif _reload_frame == 0 and _is_scan_half_done_or_over():
		_reload_frame = _frames
		print("scanning as the extension reloads: ", _is_scanning())
		print("extension reloaded: ", GDExtensionManager.reload_extension(EXTENSION))
	elif _reload_frame > 0 and _frames == _reload_frame + LOOK_FRAMES:
		_look()
	elif _reload_frame > 0 and _frames == _reload_frame + RELIST_FRAMES:
		var names := _hearth.get_property_list().map(func(property): return property["name"])
		print("hearth lists glow: ", names.has("glow"))
	elif _reload_frame > 0 and _frames > _reload_frame + RELIST_FRAMES and not _is_scanning():
		get_tree().quit()


func _node_of(path: String) -> Node2D:
	var node := Node2D.new()
	node.set_script(load(path))
	add_child(node)
	return node


func _export_glow() -> void:
	var script: Script = _hearth.get_script()
	script.source_code = script.source_code.replace(
		"export :warmth, 1", "export :warmth, 1\n        export :glow, 2"
	)
	script.reload()


# Has the editor scan files it has not seen, written first, once it is not
# scanning already, answering whether the reload may follow. On Windows,
# which unloads the old library under the scan's thread, it scans nothing
# and lets the reload follow once the editor is not scanning.
func _prepare_reload() -> bool:
	var filesystem := EditorInterface.get_resource_filesystem()
	if filesystem.is_scanning():
		return false
	if _is_library_unloaded():
		return true
	DirAccess.make_dir_recursive_absolute(SCANNED)
	for index in SCANNED_FILES:
		var file := FileAccess.open("%s/scanned_%d.rb" % [SCANNED, index], FileAccess.WRITE)
		file.store_string("class Scanned%d < Godot::Node\nend\n" % index)
	filesystem.scan()
	return filesystem.is_scanning()


func _look() -> void:
	print(
		"ember visibility connections: ",
		_ember.get_signal_connection_list("visibility_changed").size()
	)
	print("ember renamed connections: ", _ember.get_signal_connection_list("renamed").size())
	print("ember glow: ", _ember.get("glow"))
	print("ember answers: ", _ember.call("kindle"))
	print("hearth warmth: ", _hearth.get("warmth"))
	_export_glow()


# Whether the scan the probe began is past half of its files, so another
# thread is asking the language about them as the extension reloads, or has
# ended, which a machine too fast for the probe shows.
func _is_scan_half_done_or_over() -> bool:
	return (
		not _is_scanning()
		or EditorInterface.get_resource_filesystem().get_scanning_progress() >= 0.5
	)


func _is_scanning() -> bool:
	return EditorInterface.get_resource_filesystem().is_scanning()


# Whether the platform unloads the old library as the extension reloads.
func _is_library_unloaded() -> bool:
	return OS.get_name() == "Windows"
