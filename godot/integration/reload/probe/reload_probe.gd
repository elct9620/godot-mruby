@tool
extends EditorPlugin

# Gives a tool script's node and a placeholder values, reloads the extension
# under them, and prints what each holds and answers after, and how many
# connections the blocks the node's script connected left; then has the
# placeholder's script export another property, and prints whether the
# placeholder lists it. A GDScript drives it, since a Ruby probe would be
# reloaded with the extension.

const EXTENSION := "res://addons/godot_mruby/godot_mruby.gdextension"
const EMBER := "res://integration/reload/probe/ember.rb"
const HEARTH := "res://integration/reload/probe/hearth.rb"
const RELOAD_FRAME := 30
const LOOK_FRAME := 40
const RELIST_FRAME := 45

var _frames := 0
var _ember: Node2D
var _hearth: Node2D


func _enter_tree() -> void:
	_ember = _node_of(EMBER)
	_ember.set("glow", 9)
	_hearth = _node_of(HEARTH)
	_hearth.set("warmth", 4)


func _process(_delta: float) -> void:
	_frames += 1
	if _frames == RELOAD_FRAME:
		print("extension reloaded: ", GDExtensionManager.reload_extension(EXTENSION))
	elif _frames == LOOK_FRAME:
		print(
			"ember visibility connections: ",
			_ember.get_signal_connection_list("visibility_changed").size()
		)
		print("ember renamed connections: ", _ember.get_signal_connection_list("renamed").size())
		print("ember glow: ", _ember.get("glow"))
		print("ember answers: ", _ember.call("kindle"))
		print("hearth warmth: ", _hearth.get("warmth"))
		_export_glow()
	elif _frames == RELIST_FRAME:
		var names := _hearth.get_property_list().map(func(property): return property["name"])
		print("hearth lists glow: ", names.has("glow"))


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
