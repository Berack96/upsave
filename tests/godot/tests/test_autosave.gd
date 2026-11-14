extends TestCase

const Chain := preload("res://tests/test_upsave.gd")

var results: Array[UpsaveResult] = []


## An autosave in the scene tree, with its own slots.
func autosave(configure: Callable = func(_a: Autosave) -> void: pass) -> Autosave:
	var node := Autosave.new()
	node.slots = SaveSlots.new(dir.path_join("slots"), Chain.new().kit())
	node.data = Chain.new().player()
	node.meta = {"slot_name": "Auto"}
	node.saved.connect(func(result: UpsaveResult) -> void: results.append(result))
	configure.call(node)
	(Engine.get_main_loop() as SceneTree).root.add_child(node)
	return node


func saved_file(node: Autosave) -> bool:
	return FileAccess.file_exists(node.slots.path(node.slot))


func finish(node: Autosave) -> void:
	# Freed now: a node left alive would save on the `tree_exiting` of the next tests.
	node.get_parent().remove_child(node)
	node.free()
	done()


func test_save_now_writes_the_slot() -> void:
	var node := autosave()
	var result := node.save_now()
	check(result != null and result.error == Upsave.OK, "saved")
	check(saved_file(node), "file")
	check_eq(results.size(), 1, "signal")
	check_eq(node.slots.list()[0]["meta"]["slot_name"] if saved_file(node) else "", "Auto", "meta")
	finish(node)


func test_without_data_nothing_is_saved() -> void:
	var node := autosave(func(a: Autosave) -> void: a.data = null)
	check(node.save_now() == null, "no result")
	check(not saved_file(node), "no file")
	check_eq(results.size(), 0, "no signal")
	finish(node)


func timer_of(node: Autosave) -> Timer:
	for child in node.get_children():
		if child is Timer:
			return child
	return null


func test_the_timer_saves_every_interval() -> void:
	var node := autosave(func(a: Autosave) -> void: a.interval_secs = 2.5)
	var timer := timer_of(node)
	check(timer != null, "a timer")
	if timer != null:
		check_eq(timer.wait_time, 2.5, "interval")
		check(not timer.one_shot, "repeats")
		check(not timer.is_stopped(), "running")
		timer.timeout.emit()
		check(saved_file(node), "saved on timeout")
	finish(node)


func test_no_interval_no_timer() -> void:
	var node := autosave(func(a: Autosave) -> void: a.interval_secs = 0)
	var timer := timer_of(node)
	check(timer == null or timer.is_stopped(), "no running timer")
	finish(node)


func test_quitting_the_game_saves() -> void:
	var node := autosave()
	node.get_tree().root.tree_exiting.emit()
	check(saved_file(node), "saved on quit")
	finish(node)


func test_pausing_the_app_saves() -> void:
	var node := autosave()
	node.notification(Node.NOTIFICATION_APPLICATION_PAUSED)
	check(saved_file(node), "saved on pause")
	finish(node)


func test_disabled_triggers_do_not_save() -> void:
	var node := autosave(func(a: Autosave) -> void:
		a.on_quit = false
		a.on_pause = false
		a.on_scene_change = false)
	node.get_tree().root.tree_exiting.emit()
	node.notification(Node.NOTIFICATION_APPLICATION_PAUSED)
	var tree := node.get_tree()
	if tree.has_signal("scene_changed"):
		tree.emit_signal("scene_changed")
	check(not saved_file(node), "nothing saved")
	finish(node)


func test_changing_scene_saves() -> void:
	var node := autosave()
	var tree := node.get_tree()
	check(tree.has_signal("scene_changed"), "this Godot has SceneTree.scene_changed")
	if tree.has_signal("scene_changed"):
		tree.emit_signal("scene_changed")
		check(saved_file(node), "saved on scene change")
	finish(node)
