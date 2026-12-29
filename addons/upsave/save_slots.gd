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
	return folder.path_join("%s.%s" % [slot, extension])


## The slots of the folder, most recently saved first, then the damaged ones. Each is
## `{"slot", "path", "error", "message", "version", "meta"}`: only the metadata is read.
## Waits for pending background saves before scanning.
func list() -> Array[Dictionary]:
	upsave.flush()
	var slots: Array[Dictionary] = []
	if not DirAccess.dir_exists_absolute(folder):
		return slots
	var suffix := "." + extension
	for file in DirAccess.get_files_at(folder):
		if not file.ends_with(suffix):
			continue
		var slot := file.trim_suffix(suffix)
		var result := upsave.read_meta(path(slot))
		slots.append({
			"slot": slot,
			"path": path(slot),
			"error": result.error,
			"message": result.message,
			"version": result.version,
			"meta": result.meta,
		})
	slots.sort_custom(_newer_first)
	return slots


## Saves `data` in `slot`, creating the folder if needed.
func save(slot: String, data: SaveData, meta: Dictionary = {}) -> UpsaveResult:
	DirAccess.make_dir_recursive_absolute(folder)
	return upsave.save(path(slot), data, meta)


## Saves `data` in `slot` on a background thread, creating the folder if needed.
## Returns a `SaveRequest` whose `finished(result)` signal emits once on the main thread.
func save_async(slot: String, data: SaveData, meta: Dictionary = {}) -> SaveRequest:
	DirAccess.make_dir_recursive_absolute(folder)
	return upsave.save_async(path(slot), data, meta)


## Loads `slot`, from its most recent valid backup if the file is damaged.
func load(slot: String, options: Dictionary = {}) -> UpsaveResult:
	return upsave.load_or_recover(path(slot), options)


## Deletes the file of `slot` and its backups, waiting for pending background saves first.
func delete(slot: String) -> void:
	upsave.flush()
	var own := RegEx.create_from_string(
		"^%s(\\.bak\\d+|\\.v\\d+\\.bak|\\.(key\\d+|large)\\.bak2?|\\.tmp)?$" % _escape(path(slot).get_file())
	)
	for file in DirAccess.get_files_at(folder):
		if own.search(file) != null:
			DirAccess.remove_absolute(folder.path_join(file))


static func _escape(text: String) -> String:
	var escaped := ""
	for c in text:
		escaped += "\\" + c if ".^$*+?()[]{}|\\".contains(c) else c
	return escaped


func _newer_first(a: Dictionary, b: Dictionary) -> bool:
	if (a["error"] == Upsave.OK) != (b["error"] == Upsave.OK):
		return a["error"] == Upsave.OK
	return int(a["meta"].get("saved_at", 0)) > int(b["meta"].get("saved_at", 0))
