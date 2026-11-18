## Saves `data` in `slot` of `slots` every `interval_secs`, when the scene changes, when the game
## is closed and when the app is paused on mobile. The game keeps `data` and `meta` up to date.
##
## As an autoload it saves after each scene change. Inside a level scene it saves when it is freed
## after leaving the tree, as when the scene is changed, without emitting [signal saved]: its
## listeners may be freed with it. Every trigger can be turned off; [method save_now] saves on demand.
class_name Autosave
extends Node

## After each automatic save.
signal saved(result: UpsaveResult)

var slots: SaveSlots
var slot := "autosave"
var data: SaveData
var meta := {}

## Seconds between two saves; `0` for none.
@export var interval_secs := 300.0:
	set(value):
		interval_secs = value
		_restart_timer()
@export var on_scene_change := true
@export var on_quit := true
@export var on_pause := true

var _timer: Timer
## Out of the tree and not quitting: freed now means its scene was left.
var _leaving := false


func _ready() -> void:
	_timer = Timer.new()
	_timer.timeout.connect(save_now)
	add_child(_timer)
	_restart_timer()
	# The root leaves the tree only when the game quits, also through `SceneTree.quit()`.
	get_tree().root.tree_exiting.connect(_on_quit)


func _enter_tree() -> void:
	_leaving = false
	# Since Godot 4.5.
	if get_tree().has_signal("scene_changed"):
		get_tree().connect("scene_changed", _on_scene_changed)


func _exit_tree() -> void:
	_leaving = true
	if get_tree().is_connected("scene_changed", _on_scene_changed):
		get_tree().disconnect("scene_changed", _on_scene_changed)


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_PAUSED and on_pause:
		save_now()
	elif what == NOTIFICATION_PREDELETE and _leaving and on_scene_change:
		if slots != null and data != null:
			slots.save(slot, data, meta)


## Saves now; `null` without `slots` or `data`.
func save_now() -> UpsaveResult:
	if slots == null or data == null:
		return null
	var result := slots.save(slot, data, meta)
	saved.emit(result)
	return result


func _on_quit() -> void:
	_leaving = false
	if on_quit:
		save_now()


func _on_scene_changed() -> void:
	# A node of the scene just entered: the scene left already saved.
	var scene := get_tree().current_scene
	if on_scene_change and not (scene and (scene == self or scene.is_ancestor_of(self))):
		save_now()


func _restart_timer() -> void:
	if _timer == null:
		return
	_timer.stop()
	if interval_secs > 0:
		_timer.wait_time = interval_secs
		_timer.start()
