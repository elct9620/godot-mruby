extends Node
## Closes each physics frame its timer times, as the last node to take one.

var timer: Node


func _physics_process(_delta: float) -> void:
	timer.close_frame()
