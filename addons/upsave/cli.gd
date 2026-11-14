## Headless commands for CI: `godot --headless --script res://addons/upsave/cli.gd -- check` exits
## with 1 if the `SaveData` classes changed and no migration was generated for them, or if there
## are no migrations yet.
extends SceneTree

const Migrations := preload("res://addons/upsave/editor/migrations.gd")


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args != PackedStringArray(["check"]):
		printerr("usage: godot --headless --script res://addons/upsave/cli.gd -- check")
		quit(2)
		return
	var error := Migrations.check(Migrations.DIR)
	if error != "":
		printerr(error)
		quit(1)
		return
	print("upsave: the migrations are up to date")
	quit(0)
