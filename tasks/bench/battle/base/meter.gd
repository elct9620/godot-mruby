extends Node
## Plays a battle scene round after round and prints the physics frames the
## rounds took, their wall time, the longest any frame's physics took, and
## how the last round ended. A frame's physics is timed from this node's
## callback, which runs first, to the closer's, which runs last, so the
## rounds' setup between frames stays out of it. This node is GDScript so
## that timing adds no Ruby to either language's battle.

var scene: PackedScene
var wave := 0
var rounds := 0
var round_count := 0
var frames := 0
var start := 0
var frame_start := 0
var worst_frame := 0
var battle: Node


func _ready() -> void:
	var args := OS.get_cmdline_user_args()
	scene = load(args[0])
	wave = int(args[1])
	rounds = int(args[2])
	process_physics_priority = -1000
	var closer := Node.new()
	closer.set_script(load("res://closer.gd"))
	closer.process_physics_priority = 1000
	closer.timer = self
	add_child(closer)
	start = Time.get_ticks_usec()
	_play()


func _physics_process(_delta: float) -> void:
	frames += 1
	frame_start = Time.get_ticks_usec()


func close_frame() -> void:
	worst_frame = maxi(worst_frame, Time.get_ticks_usec() - frame_start)


func _play() -> void:
	battle = scene.instantiate()
	battle.wave = wave
	battle.connect("finished", _on_finished)
	add_child(battle)


func _on_finished() -> void:
	round_count += 1
	var breached: bool = battle.call("breached") == true
	battle.queue_free()
	if round_count < rounds:
		_play.call_deferred()
		return
	print(
		(
			"battle frames=%d usec=%d worst_frame_usec=%d breached=%s"
			% [frames, Time.get_ticks_usec() - start, worst_frame, breached]
		)
	)
	get_tree().quit()
