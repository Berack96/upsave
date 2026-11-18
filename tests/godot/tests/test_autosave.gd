extends TestCase

const Chain := preload("res://tests/test_upsave.gd")

var results: Array[UpsaveResult] = []


## An autosave in the scene tree, under `parent` or the root, with its own slots.
func autosave(
	configure: Callable = func(_a: Autosave) -> void: pass, parent: Node = null
) -> Autosave:
	var node := Autosave.new()
	node.slots = SaveSlots.new(dir.path_join("slots"), Chain.new().kit())
	node.data = Chain.new().player()
	node.meta = {"slot_name": "Auto"}
	node.saved.connect(func(result: UpsaveResult) -> void: results.append(result))
	configure.call(node)
	(parent if parent else (Engine.get_main_loop() as SceneTree).root).add_child(node)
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
		check_eq(results.size(), 1, "saved once")
	finish(node)


## A level scene made the current scene, as `change_scene_to_*` leaves it.
func level() -> Node:
	var tree := Engine.get_main_loop() as SceneTree
	var scene := Node.new()
	tree.root.add_child(scene)
	tree.current_scene = scene
	return scene


## Frees `scene` like `change_scene_to_*` does with the scene being left.
func leave(scene: Node) -> void:
	scene.get_parent().remove_child(scene)
	scene.free()


func test_leaving_the_scene_saves() -> void:
	var scene := level()
	var node := autosave(func(_a: Autosave) -> void: pass, scene)
	var path := node.slots.path(node.slot)
	leave(scene)
	check(FileAccess.file_exists(path), "saved with the scene being left")
	check_eq(results.size(), 0, "no signal: its listeners may be freed")
	done()


func test_entering_a_scene_does_not_save() -> void:
	var scene := level()
	autosave(func(_a: Autosave) -> void: pass, scene)
	(Engine.get_main_loop() as SceneTree).emit_signal("scene_changed")
	check_eq(results.size(), 0, "the scene left saves, not the one entered")
	leave(scene)
	done()


func test_quitting_inside_a_scene_is_not_a_scene_change() -> void:
	var scene := level()
	var node := autosave(func(a: Autosave) -> void: a.on_quit = false, scene)
	var path := node.slots.path(node.slot)
	# The order of `SceneTree.quit()`: children leave the tree, then the root, then the nodes are freed.
	scene.get_parent().remove_child(scene)
	(Engine.get_main_loop() as SceneTree).root.tree_exiting.emit()
	scene.free()
	check(not FileAccess.file_exists(path), "nothing saved")
	done()


func test_leaving_the_scene_without_on_scene_change_does_not_save() -> void:
	var scene := level()
	var node := autosave(func(a: Autosave) -> void: a.on_scene_change = false, scene)
	var path := node.slots.path(node.slot)
	leave(scene)
	check(not FileAccess.file_exists(path), "nothing saved")
	done()
