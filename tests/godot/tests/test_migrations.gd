extends TestCase

const Migrations := preload("res://addons/upsave/editor/migrations.gd")
const SNAPSHOTS := "res://upsave/migrations/"
const PLAYER := preload("res://player_data.gd")


func snapshot(folder: String) -> String:
	return FileAccess.get_file_as_string(SNAPSHOTS + folder + "/schema.json")


## Writes an `index.tres` in the test folder whose only migration has the snapshot `schema`.
func write_index(schema: String) -> void:
	var migration := SaveMigration.new()
	migration.version = 1
	migration.name = "init"
	migration.schema = schema
	var index := SaveMigrations.new()
	index.migrations = [migration] as Array[SaveMigration]
	check_eq(ResourceSaver.save(index, dir.path_join("index.tres")), OK, "index written")


func index() -> SaveMigrations:
	return ResourceLoader.load(dir.path_join("index.tres"), "", ResourceLoader.CACHE_MODE_REPLACE)


func test_the_schema_of_a_class_matches_its_snapshot() -> void:
	var result := Migrations.schema_of(PLAYER)
	check_eq(result.get("error", ""), "", "error")
	var upsave := Upsave.new()
	write_index(snapshot("0003_drop_legacy"))
	upsave.migrations = index()
	var diff := upsave.schema_diff(result.get("schema", ""))
	check_eq(diff.error, Upsave.OK, "diff: %s" % diff.message)
	check_eq(diff.diff, {}, "diff")
	done()


func test_an_untyped_dictionary_cannot_be_saved() -> void:
	var result := Migrations.schema_of(preload("res://holder.gd"))
	check("choice" in result.get("error", ""), "error names the field: %s" % result)
	done()


func test_the_first_migration_has_only_the_snapshot() -> void:
	check("no migrations" in Migrations.check(dir), "check without migrations fails")
	check_eq(Migrations.generate(dir, "init", PLAYER, {}), "", "generate")
	check(FileAccess.file_exists(dir.path_join("0001_init/schema.json")), "schema.json written")
	check(not FileAccess.file_exists(dir.path_join("0001_init/migration.gd")), "no migration.gd")
	var migrations := index().migrations
	check_eq(migrations.size(), 1, "migrations in the index")
	check_eq(migrations[0].version, 1, "version")
	check_eq(migrations[0].name, "init", "name")
	check_eq(Migrations.check(dir), "", "check")
	done()


func test_check_fails_until_the_migration_exists_and_the_game_applies_it() -> void:
	write_index(snapshot("0001_init"))
	var error := Migrations.check(dir)
	check("+ inventory" in error, "check shows the diff: %s" % error)
	check("- legacy_score" in error, "check shows the removed field: %s" % error)

	var state := Migrations.state(dir)
	check_eq(state.get("root"), PLAYER, "root class from the latest snapshot")
	check_eq(state.get("version"), 2, "next version")
	check_eq(Migrations.generate(dir, "add_pet", PLAYER, {}), "", "generate")
	check_eq(Migrations.check(dir), "", "check after the migration")
	check(Migrations.generate(dir, "again", PLAYER, {}) != "", "nothing to generate")
	var migrations := index().migrations
	check_eq(migrations.size(), 2, "migrations in the index")
	check_eq(migrations[1].version, 2, "version")
	check_eq(migrations[1].name, "add_pet", "name")
	check_eq(migrations[1].destructive, true, "legacy_score is lost")
	check_eq(migrations[1].schema, FileAccess.get_file_as_string(dir.path_join("0002_add_pet/schema.json")), "schema")

	# A file of version 1 loads into the current class.
	var old := OldPlayer.new()
	old.name = "Ada"
	old.hp = 30
	var v1 := Upsave.new()
	v1.migrations = SaveMigrations.new()
	v1.migrations.migrations = [migrations[0]] as Array[SaveMigration]
	var path := dir.path_join("slot.sav")
	var saved := v1.save(path, old, {})
	check_eq(saved.error, Upsave.OK, "save v1: %s" % saved.message)
	var upsave := Upsave.new()
	upsave.migrations = index()
	var loaded := upsave.load(path, {"allow_destructive": true})
	check_eq(loaded.error, Upsave.OK, "load: %s" % loaded.message)
	var data := loaded.data as PlayerData
	check(data != null, "the data is a PlayerData")
	if data != null:
		check_eq(data.name, "Ada", "name copied")
		check_eq(data.hp, 30, "hp copied")
		check_eq(data.inventory, [] as Array[int], "inventory default")
		check_eq(data.pet, null, "pet default")
	done()


func test_a_confirmed_rename_copies_the_value_and_is_not_destructive() -> void:
	write_index(snapshot("0003_drop_legacy").replace('"name":"hp"', '"name":"vitality"'))
	var state := Migrations.state(dir)
	check_eq(state.get("renames"), [["vitality", "hp"]], "rename candidates")
	check_eq(state.get("diff", {}).get("destructive"), true, "destructive without the rename")

	check_eq(Migrations.generate(dir, "rename_hp", PLAYER, {"vitality": "hp"}), "", "generate")
	var migration := index().migrations[1]
	check_eq(migration.destructive, false, "a rename is not destructive")
	var old := {
		"name": "Ada", "vitality": 30, "inventory": [], "position": Vector2.ZERO, "pet": null,
		"stats": {}
	}
	check_eq(migration.call("migrate", old).get("hp"), 30, "hp from vitality")
	done()


func test_the_diff_is_readable() -> void:
	write_index(snapshot("0003_drop_legacy"))
	var upsave := Upsave.new()
	upsave.migrations = index()
	var schema := snapshot("0003_drop_legacy").replace(
		'{"name":"hp","type":"i64"}', '{"name":"hp","type":"i32"},{"name":"level","type":"u8"}'
	)
	var text := Migrations.describe(upsave.schema_diff(schema).diff)
	check("PlayerData" in text, "type: %s" % text)
	check("+ level: u8" in text, "added: %s" % text)
	check("~ hp: i64 -> i32" in text, "changed: %s" % text)
	done()


func test_a_broken_index_is_an_error_and_is_not_replaced() -> void:
	var file := FileAccess.open(dir.path_join("index.tres"), FileAccess.WRITE)
	file.store_string("not a resource")
	file.close()
	check(Migrations.check(dir) != "", "check fails")
	check(Migrations.generate(dir, "init", PLAYER, {}) != "", "generate fails")
	check_eq(FileAccess.get_file_as_string(dir.path_join("index.tres")), "not a resource", "index kept")
	check(not DirAccess.dir_exists_absolute(dir.path_join("0001_init")), "no folder left")
	done()


func test_two_fields_cannot_be_renamed_to_the_same_one() -> void:
	write_index(snapshot("0003_drop_legacy").replace('"name":"hp"', '"name":"vitality"'))
	var error := Migrations.generate(dir, "x", PLAYER, {"vitality": "hp", "legacy": "hp"})
	check("hp" in error, "error: %s" % error)
	check(not DirAccess.dir_exists_absolute(dir.path_join("0002_x")), "no folder left")
	done()
