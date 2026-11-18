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
static func inspect(upsave: Upsave, path: String) -> Dictionary:
	var result := upsave.read_meta(path)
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


## Checks the file at `path`, or every save of the folder at `path` (backups excluded).
static func verify(upsave: Upsave, path: String) -> Dictionary:
	var files := [path]
	if DirAccess.dir_exists_absolute(path):
		files = Array(DirAccess.get_files_at(path)).filter(func(f: String) -> bool:
			return not f.get_extension().begins_with("bak")).map(path.path_join)
	var lines := []
	var failed := false
	for file in files:
		var result := upsave.verify(file)
		failed = failed or result.error != Upsave.OK
		var outcome := "ok" if result.message == "" else result.message
		lines.append("%s: %s" % [file, outcome])
	return {"text": "\n".join(lines), "failed": failed}


## Brings the saves of the folder `dir` to the latest version; a dry run writes nothing.
static func migrate(upsave: Upsave, dir: String, dry_run: bool, allow_destructive: bool) -> Dictionary:
	var options := {"dry_run": dry_run, "allow_destructive": allow_destructive}
	var result := upsave.migrate_folder(dir, options)
	if result.error != Upsave.OK:
		return {"text": "%s: %s" % [dir, result.message], "failed": true}
	var report := result.report
	var lines := []
	for file in report["migrated"]:
		lines.append("%s: version %d -> %d" % [file, report["migrated"][file], report["latest"]])
	for file in report["up_to_date"]:
		lines.append("%s: up to date" % file)
	for file in report["failed"]:
		lines.append("%s: failed: %s" % [file, report["failed"][file]])
	if dry_run:
		lines.append("Dry run: no file was written.")
	return {"text": "\n".join(lines), "failed": not report["failed"].is_empty()}
