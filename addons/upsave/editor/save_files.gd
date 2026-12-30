## Inspect, verify and migrate save files, for the editor panel and the headless commands. Each
## returns `{"text", "failed"}`: a report to show, and whether something went wrong.
@tool
extends RefCounted

const Migrations := preload("migrations.gd")


## An `Upsave` with the migrations of `upsave/migrations`.
static func upsave() -> Upsave:
	var result := Upsave.new()
	result.migrations = Migrations.load_index(Migrations.DIR)
	return result


## The header and the metadata of the file at `path`.
static func inspect(kit: Upsave, path: String) -> Dictionary:
	var result := kit.read_meta(path)
	if result.error != Upsave.OK:
		return {"text": "%s: %s" % [path, result.message], "failed": true}
	var meta := result.meta
	var lines := [
		"format: %s" % result.header["format"],
		"compression: %s" % result.header["compression"],
		"schema version: %d" % result.version,
		"schema hash: %s" % result.header["schema_hash"],
		"slot name: %s" % meta.get("slot_name", ""),
		"saved at: %s" % Time.get_datetime_string_from_unix_time(meta.get("saved_at", 0), true),
		"play time: %s s" % meta.get("play_time_secs", 0),
	]
	var fields: Dictionary = meta.get("fields", {})
	for key in fields:
		lines.append("%s: %s" % [key, fields[key]])
	var screenshot: Variant = meta.get("screenshot")
	if screenshot is PackedByteArray and not screenshot.is_empty():
		lines.append("screenshot: %d bytes" % screenshot.size())
	return {"text": "\n".join(lines), "failed": false}


## Checks the file at `path`, or every file of the folder at `path` but backups and the
## `.uid` and `.import` of Godot.
static func verify(kit: Upsave, path: String) -> Dictionary:
	var files := [path]
	if DirAccess.dir_exists_absolute(path):
		files = Array(DirAccess.get_files_at(path)).filter(func(f: String) -> bool:
			var extension := f.get_extension()
			return not extension.begins_with("bak") and extension not in ["uid", "import"]
			).map(path.path_join)
	var lines := []
	var failed := false
	for file in files:
		var result := kit.verify(file)
		failed = failed or result.error != Upsave.OK
		var outcome := "ok" if result.message == "" else result.message
		lines.append("%s: %s" % [file, outcome])
	return {"text": "\n".join(lines), "failed": failed}


## Brings the saves of the folder `dir` to the latest version; a dry run writes nothing. The keys of
## encrypted saves are only in the game: they fail, and the report says to migrate them from there.
static func migrate(kit: Upsave, dir: String, dry_run: bool, allow_destructive: bool) -> Dictionary:
	var options := {"dry_run": dry_run, "allow_destructive": allow_destructive}
	var result := kit.migrate_folder(dir, options)
	if result.error != Upsave.OK:
		return {"text": "%s: %s" % [dir, result.message], "failed": true}
	var text: String = result.report["text"]
	var encrypted := func(file: String) -> bool:
		var checked := kit.verify(file)
		return checked.error == Upsave.OK and checked.message != ""
	if result.report["failed"].keys().any(encrypted):
		text += "Encrypted saves cannot be migrated here: call `migrate_folder` from the game, with its `keys`.\n"
	if dry_run:
		text += "Dry run: no file was written."
	return {"text": text.strip_edges(), "failed": not result.report["failed"].is_empty()}
