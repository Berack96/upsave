## The save files of a folder, one per slot: `<folder>/<slot>.<extension>`.
class_name SaveSlots
extends RefCounted

var folder: String
var extension := "sav"
var upsave: Upsave


func _init(slots_folder: String, with: Upsave) -> void:
	folder = slots_folder
	upsave = with


## Path of the file of `slot`.
func path(slot: String) -> String:
	return ""


## The slots of the folder, most recently saved first, then the damaged ones. Each is
## `{"slot", "path", "error", "message", "version", "meta"}`: only the metadata is read.
func list() -> Array[Dictionary]:
	return []


## Saves `data` in `slot`, creating the folder if needed.
func save(slot: String, data: SaveData, meta: Dictionary = {}) -> UpsaveResult:
	return null


## Loads `slot`, from its most recent valid backup if the file is damaged.
func load(slot: String, options: Dictionary = {}) -> UpsaveResult:
	return null


## Deletes the file of `slot` and its backups.
func delete(slot: String) -> void:
	pass
