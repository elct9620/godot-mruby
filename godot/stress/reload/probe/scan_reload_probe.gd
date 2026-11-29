@tool
extends EditorPlugin

# Writes thousands of files the editor has not seen, has it scan them, and
# reloads the extension each time the scan passes another fifth of them, so
# the scan's thread may be asking the language about a file as the old
# library unloads, as the editor reloads after its scan begins when it
# regains focus. It prints how many reloads the scan was running for, and
# ends the editor once the scan is over. A GDScript drives it, since a Ruby
# probe would be reloaded with the extension.

const EXTENSION := "res://addons/godot_mruby/godot_mruby.gdextension"
const START_FRAME := 30
const SCANNED := "res://stress/reload/probe/scanned"
const SCANNED_FILES := 3000

const RELOAD_SHARES: Array[float] = [0.2, 0.4, 0.6, 0.8]

var _frames := 0
var _is_scan_started := false
var _reloads := 0


func _process(_delta: float) -> void:
	_frames += 1
	if _frames < START_FRAME:
		return
	if not _is_scan_started:
		_is_scan_started = _scan_new_files()
	elif not _is_scanning():
		print("reloads while scanning: ", _reloads)
		get_tree().quit()
	elif _reloads < RELOAD_SHARES.size() and _scanned_share() >= RELOAD_SHARES[_reloads]:
		_reloads += 1
		print("extension reloaded: ", GDExtensionManager.reload_extension(EXTENSION))


# Writes files the editor has not seen and has it scan them, once it is not
# scanning already, answering whether the scan began.
func _scan_new_files() -> bool:
	var filesystem := EditorInterface.get_resource_filesystem()
	if filesystem.is_scanning():
		return false
	DirAccess.make_dir_recursive_absolute(SCANNED)
	for index in SCANNED_FILES:
		var file := FileAccess.open("%s/scanned_%d.rb" % [SCANNED, index], FileAccess.WRITE)
		file.store_string("class Scanned%d < Godot::Node\nend\n" % index)
	filesystem.scan()
	return filesystem.is_scanning()


func _scanned_share() -> float:
	return EditorInterface.get_resource_filesystem().get_scanning_progress()


func _is_scanning() -> bool:
	return EditorInterface.get_resource_filesystem().is_scanning()
