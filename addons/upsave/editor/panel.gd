## Editor panel: the diff of the `SaveData` classes from the latest snapshot, and the button that
## generates the migration, asking first which removed fields were renamed. Below, the tools to
## inspect, verify and migrate save files.
@tool
extends VBoxContainer

const Migrations := preload("migrations.gd")
const SaveFiles := preload("save_files.gd")

var _root := LineEdit.new()
var _status := Label.new()
var _diff := TextEdit.new()
var _name := LineEdit.new()
var _generate := Button.new()
var _renames := ConfirmationDialog.new()
var _checks := VBoxContainer.new()
var _state := {}
var _save_path := LineEdit.new()
var _dry_run := CheckBox.new()
var _destructive := CheckBox.new()
var _output := TextEdit.new()
var _browse := EditorFileDialog.new()


func _init() -> void:
	name = "upsave"
	_root.placeholder_text = "Root SaveData class"
	_root.text_submitted.connect(func(_text: String) -> void: refresh())
	var reload := Button.new()
	reload.text = "Refresh"
	reload.pressed.connect(refresh)
	var top := HBoxContainer.new()
	_root.size_flags_horizontal = SIZE_EXPAND_FILL
	top.add_child(_root)
	top.add_child(reload)
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_diff.editable = false
	_diff.size_flags_vertical = SIZE_EXPAND_FILL
	_name.placeholder_text = "Migration name, e.g. add_inventory"
	_generate.text = "Generate migration"
	_generate.pressed.connect(_on_generate_pressed)
	_renames.title = "Renamed fields"
	_renames.add_child(_checks)
	_renames.confirmed.connect(_write)
	for child in [top, _status, _diff, _name, _generate, _renames]:
		add_child(child)
	_add_save_tools()


## Save files: a file or folder, `user://` included, and the three tools.
func _add_save_tools() -> void:
	var title := Label.new()
	title.text = "Save files"
	_save_path.placeholder_text = "Save file or folder"
	_save_path.size_flags_horizontal = SIZE_EXPAND_FILL
	var browse := Button.new()
	browse.text = "Browse"
	browse.pressed.connect(_browse.popup_file_dialog)
	_browse.file_mode = EditorFileDialog.FILE_MODE_OPEN_ANY
	_browse.access = EditorFileDialog.ACCESS_FILESYSTEM
	_browse.file_selected.connect(func(path: String) -> void: _save_path.text = path)
	_browse.dir_selected.connect(func(path: String) -> void: _save_path.text = path)
	var path_row := HBoxContainer.new()
	path_row.add_child(_save_path)
	path_row.add_child(browse)
	var tools := HBoxContainer.new()
	var actions := {
		"Inspect": func() -> Dictionary: return SaveFiles.inspect(SaveFiles.upsave(), _save_path.text),
		"Verify": func() -> Dictionary: return SaveFiles.verify(SaveFiles.upsave(), _save_path.text),
		"Migrate": _migrate,
	}
	for label in actions:
		var button := Button.new()
		button.text = label
		button.pressed.connect(func() -> void: _output.text = actions[label].call()["text"])
		tools.add_child(button)
	_dry_run.text = "Dry run"
	_dry_run.button_pressed = true
	_destructive.text = "Allow destructive"
	tools.add_child(_dry_run)
	tools.add_child(_destructive)
	_output.editable = false
	_output.size_flags_vertical = SIZE_EXPAND_FILL
	for child in [HSeparator.new(), title, path_row, tools, _output, _browse]:
		add_child(child)


## Runs `cli.gd -- migrate` in a headless Godot: the migration scripts are not `@tool`, so they
## run only outside the editor, as in the game.
func _migrate() -> Dictionary:
	var args := ["--headless", "--path", ProjectSettings.globalize_path("res://"),
		"--script", "res://addons/upsave/cli.gd", "--", "migrate", _save_path.text]
	if _dry_run.button_pressed:
		args.append("--dry-run")
	if _destructive.button_pressed:
		args.append("--allow-destructive")
	var output := []
	var code := OS.execute(OS.get_executable_path(), args, output, true)
	var lines := "".join(output).split("\n")
	# Godot prints its banner first; the report is what follows it.
	var report := Array(lines).filter(func(l: String) -> bool:
		return l != "" and not l.begins_with("Godot Engine") and not l.begins_with("Initialize godot-rust"))
	return {"text": "\n".join(report), "failed": code != 0}


func _ready() -> void:
	refresh()


func refresh() -> void:
	var root: Script = null
	if _root.text != "":
		root = Migrations.class_script(_root.text)
	_state = Migrations.state(Migrations.DIR, root)
	if _root.text != "" and root == null:
		_state["error"] = "no class named %s" % _root.text
	elif _state.has("root"):
		_root.text = _state["root"].get_global_name()
	var version: int = _state["version"]
	if _state.has("error"):
		_status.text = _state["error"]
	elif version == 1:
		_status.text = "No migrations yet: generate the first one."
	elif _state["diff"].is_empty():
		_status.text = "Up to date with version %d." % (version - 1)
	else:
		_status.text = "The schema changed: generate migration %d." % version
	_diff.text = Migrations.describe(_state["diff"])
	_generate.disabled = _state.has("error") or (version > 1 and _state["diff"].is_empty())
	if version == 1 and _name.text == "":
		_name.text = "init"


func _on_generate_pressed() -> void:
	refresh()
	if _state.has("error"):
		return
	if _state["renames"].is_empty():
		_write()
		return
	for check in _checks.get_children():
		check.free()
	for rename in _state["renames"]:
		var check := CheckBox.new()
		check.text = "Was %s renamed to %s?" % rename
		check.set_meta("rename", rename)
		_checks.add_child(check)
	_renames.popup_centered()


func _write() -> void:
	var renames := {}
	for check: CheckBox in _checks.get_children():
		if check.button_pressed:
			var rename: Array = check.get_meta("rename")
			renames[rename[0]] = rename[1]
	for check in _checks.get_children():
		check.free()
	var error := Migrations.generate(Migrations.DIR, _name.text, _state["root"], renames)
	if error != "":
		_status.text = error
		return
	_name.text = ""
	EditorInterface.get_resource_filesystem().scan()
	refresh()
