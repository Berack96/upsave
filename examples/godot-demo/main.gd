## Demo of upsave: play, save in slots, autosave, load old saves through a migration, settings.
extends Control

const EXAMPLE_SAVE := "res://example_saves/old_game.sav"

## Where the slots and the settings live; the check of the demo points them elsewhere.
var saves_folder := "user://saves"
var settings_path := "user://settings.json"

var data := GameData.new()
var slots: SaveSlots
var autosave: Autosave
var settings: DemoSettings

var _status := Label.new()
var _message := Label.new()
var _slot_list := VBoxContainer.new()
var _volume := HSlider.new()
var _fullscreen := CheckBox.new()


func _ready() -> void:
	var upsave := Upsave.new()
	upsave.migrations = load("res://upsave/migrations/index.tres")
	slots = SaveSlots.new(saves_folder, upsave)
	_add_example_save()

	autosave = Autosave.new()
	autosave.slots = slots
	autosave.interval_secs = 60
	autosave.saved.connect(func(_result: UpsaveResult) -> void: refresh())
	add_child(autosave)

	_build_ui()
	load_settings()
	use(GameData.new())


## The data to play with and to autosave.
func use(new_data: GameData) -> void:
	data = new_data
	autosave.data = data
	autosave.meta = {"slot_name": "Autosave"}
	refresh()


func play() -> void:
	data.level += 1
	data.gold += 10
	data.inventory.append("potion %d" % data.level)
	data.position += Vector2(1, 0.5)
	refresh()


## Saves in a new slot and returns its name.
func save_new_slot() -> String:
	var number := 1
	while FileAccess.file_exists(slots.path("slot_%d" % number)):
		number += 1
	var slot := "slot_%d" % number
	var result := slots.save(slot, data, {"slot_name": "%s, level %d" % [data.name, data.level]})
	_show(result, "Saved in %s" % slot)
	refresh()
	return slot


func load_slot(slot: String) -> UpsaveResult:
	var result := slots.load(slot)
	if result.error == Upsave.OK:
		use(result.data as GameData)
	_show(result, "Loaded %s (written by version %d)" % [slot, result.version])
	return result


func delete_slot(slot: String) -> void:
	slots.delete(slot)
	refresh()


func load_settings() -> void:
	settings = Settings.load(settings_path, DemoSettings)
	_volume.set_value_no_signal(settings.volume)
	_fullscreen.set_pressed_no_signal(settings.fullscreen)


func save_settings() -> void:
	settings.volume = _volume.value
	settings.fullscreen = _fullscreen.button_pressed
	Settings.save(settings_path, settings)


func refresh() -> void:
	_status.text = "%s - level %d, %d gold, %d items, at %s" % [
		data.name, data.level, data.gold, data.inventory.size(), data.position
	]
	for child in _slot_list.get_children():
		child.queue_free()
	for entry in slots.list():
		var row := HBoxContainer.new()
		var label := Label.new()
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		if entry["error"] == Upsave.OK:
			var saved_at := Time.get_datetime_string_from_unix_time(entry["meta"]["saved_at"], true)
			label.text = "%s - %s - version %d" % [entry["meta"]["slot_name"], saved_at, entry["version"]]
		else:
			label.text = "%s - damaged: %s" % [entry["slot"], entry["message"]]
		row.add_child(label)
		row.add_child(_button("Load", load_slot.bind(entry["slot"])))
		row.add_child(_button("Delete", delete_slot.bind(entry["slot"])))
		_slot_list.add_child(row)


## On the first run, a save of version 1 among the slots, to load through the migration.
func _add_example_save() -> void:
	DirAccess.make_dir_recursive_absolute(saves_folder)
	var target := slots.path("old_game")
	if not FileAccess.file_exists(target):
		DirAccess.copy_absolute(EXAMPLE_SAVE, target)


func _show(result: UpsaveResult, success: String) -> void:
	_message.text = success if result.error == Upsave.OK else "Error %d: %s" % [result.error, result.message]


func _build_ui() -> void:
	var box := VBoxContainer.new()
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, 16)
	add_child(box)
	box.add_child(_status)
	var actions := HBoxContainer.new()
	actions.add_child(_button("Play", play))
	actions.add_child(_button("Save in a new slot", save_new_slot))
	actions.add_child(_button("New game", func() -> void: use(GameData.new())))
	box.add_child(actions)
	box.add_child(_message)
	var title := Label.new()
	title.text = "Slots"
	box.add_child(title)
	box.add_child(_slot_list)

	var options := HBoxContainer.new()
	var volume := Label.new()
	volume.text = "Volume"
	options.add_child(volume)
	_volume.max_value = 1
	_volume.step = 0.05
	_volume.custom_minimum_size.x = 200
	_volume.value_changed.connect(func(_v: float) -> void: save_settings())
	options.add_child(_volume)
	_fullscreen.text = "Fullscreen"
	_fullscreen.toggled.connect(func(_on: bool) -> void: save_settings())
	options.add_child(_fullscreen)
	box.add_child(options)


func _button(text: String, action: Callable) -> Button:
	var button := Button.new()
	button.text = text
	button.pressed.connect(func() -> void: action.call())
	return button
