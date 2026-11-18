## Headless commands, `godot --headless --script res://addons/upsave/cli.gd -- <command>`:
## - `check`: exits with 1 if the `SaveData` classes changed and no migration was generated for
##   them, or if there are no migrations yet; for CI.
## - `inspect <file>`: the header and the metadata of a save.
## - `verify <file or folder>`: checks the saves without migrating them.
## - `migrate <folder> [--dry-run] [--allow-destructive]`: brings the saves to the latest version.
## The other commands exit with 1 when a file fails.
extends SceneTree

const Migrations := preload("res://addons/upsave/editor/migrations.gd")
const SaveFiles := preload("res://addons/upsave/editor/save_files.gd")
const USAGE := "usage: godot --headless --script res://addons/upsave/cli.gd -- check | inspect <file> | verify <path> | migrate <folder> [--dry-run] [--allow-destructive]"


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	var flags := args.slice(2)
	var result := {}
	match Array(args.slice(0, 2)):
		["check"]:
			var error := Migrations.check(Migrations.DIR)
			result = {"text": error, "failed": error != ""}
			if error == "":
				result["text"] = "upsave: the migrations are up to date"
		["inspect", var file] when flags.is_empty():
			result = SaveFiles.inspect(SaveFiles.upsave(), file)
		["verify", var path] when flags.is_empty():
			result = SaveFiles.verify(SaveFiles.upsave(), path)
		["migrate", var folder] when Array(flags).all(func(f: String) -> bool:
				return f in ["--dry-run", "--allow-destructive"]):
			var dry_run := flags.has("--dry-run")
			result = SaveFiles.migrate(SaveFiles.upsave(), folder, dry_run, flags.has("--allow-destructive"))
		_:
			printerr(USAGE)
			quit(2)
			return
	if result["failed"]:
		printerr(result["text"])
	else:
		print(result["text"])
	quit(1 if result["failed"] else 0)
