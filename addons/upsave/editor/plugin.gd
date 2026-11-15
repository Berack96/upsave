## Adds the upsave panel and blocks running the game while a migration is missing.
@tool
extends EditorPlugin

const Migrations := preload("migrations.gd")

var _panel: Control


func _enter_tree() -> void:
	_panel = preload("panel.gd").new()
	add_control_to_dock(DOCK_SLOT_RIGHT_UL, _panel)
	resource_saved.connect(_on_resource_saved)


func _exit_tree() -> void:
	resource_saved.disconnect(_on_resource_saved)
	remove_control_from_docks(_panel)
	_panel.free()


func _build() -> bool:
	# A project without migrations does not save with upsave.
	if Migrations.load_index(Migrations.DIR) == null:
		return true
	var error := Migrations.check(Migrations.DIR)
	if error != "":
		push_error("upsave: " + error)
	return error == ""


func _on_resource_saved(resource: Resource) -> void:
	if resource is Script:
		_panel.refresh()
