# Checks the demo headless: saves, autosaves, lists the slots, loads a save of version 1 through
# its migration, and keeps the settings when one of them has the wrong type. Exits with 1 on failure.
extends SceneTree

const SAVES := "res://.saves"

var failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	_clean(SAVES)
	var script: GDScript = load("res://main.gd")
	if script == null or not script.can_instantiate():
		print("FAIL the main script does not compile")
		quit(1)
		return
	var main = load("res://main.tscn").instantiate()
	main.saves_folder = SAVES.path_join("saves")
	main.settings_path = SAVES.path_join("settings.json")
	root.add_child(main)

	var listed: Array = main.slots.list()
	_check(listed.size() == 1 and listed[0]["slot"] == "old_game", "the example save is listed")
	_check(listed.size() == 1 and listed[0]["version"] == 1, "the example save is of version 1")

	var result: UpsaveResult = main.load_slot("old_game")
	_check(result.error == Upsave.OK, "the save of version 1 loads: %s" % result.message)
	_check(main.data is GameData and main.data.name == "Grace", "with its data")
	_check(main.data is GameData and main.data.inventory.is_empty(), "migrated: an empty inventory")

	main.play()
	var slot: String = main.save_new_slot()
	var reloaded: UpsaveResult = main.load_slot(slot)
	_check(reloaded.error == Upsave.OK and reloaded.version == 2, "the new slot loads at version 2")
	_check(main.data.level == 8 and main.data.inventory.size() == 1, "with the played data")

	var autosaved: UpsaveResult = main.autosave.save_now()
	_check(autosaved != null and autosaved.error == Upsave.OK, "autosave")
	var slots: Array = main.slots.list().map(func(e: Dictionary) -> String: return e["slot"])
	_check(slots.size() == 3 and slots.has("autosave") and slots.has(slot), "three slots: %s" % [slots])

	main._volume.value = 0.3
	main._fullscreen.button_pressed = true
	var json: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(main.settings_path))
	json["volume"] = "loud"
	var file := FileAccess.open(main.settings_path, FileAccess.WRITE)
	file.store_string(JSON.stringify(json))
	file.close()
	main.load_settings()
	_check(main.settings.volume == 0.8, "a setting of the wrong type goes back to its default")
	_check(main.settings.fullscreen, "the other settings are kept")

	for failure in failures:
		print("FAIL ", failure)
	print("demo: %d failed" % failures.size())
	quit(1 if failures.size() > 0 else 0)


func _check(condition: bool, message: String) -> void:
	if not condition:
		failures.append(message)


func _clean(path: String) -> void:
	DirAccess.make_dir_recursive_absolute(path)
	for folder in DirAccess.get_directories_at(path):
		_clean(path.path_join(folder))
		DirAccess.remove_absolute(path.path_join(folder))
	for file in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(file))
