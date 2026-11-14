## Editor panel: the diff of the `SaveData` classes from the latest snapshot, and the button that
## generates the migration, asking first which removed fields were renamed.
@tool
extends VBoxContainer

const Migrations := preload("migrations.gd")

var _root := LineEdit.new()
var _status := Label.new()
var _diff := TextEdit.new()
var _name := LineEdit.new()
var _generate := Button.new()
var _renames := ConfirmationDialog.new()
var _checks := VBoxContainer.new()
var _state := {}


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
