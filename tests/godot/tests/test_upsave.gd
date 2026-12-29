extends TestCase

const NAMES := ["0001_init", "0002_add_inventory", "0003_drop_legacy"]


## The chain of the test migrations up to `latest`, built as `index.tres` would be.
func chain(latest: int) -> SaveMigrations:
	var list: Array[SaveMigration] = []
	for i in latest:
		var folder: String = "res://upsave/migrations/" + NAMES[i]
		var migration: SaveMigration
		if i == 0:
			migration = SaveMigration.new()
		else:
			migration = load(folder + "/migration.gd").new()
		migration.version = i + 1
		migration.name = NAMES[i].substr(5)
		migration.schema = FileAccess.get_file_as_string(folder + "/schema.json")
		migration.destructive = i == 2
		list.append(migration)
	var migrations := SaveMigrations.new()
	migrations.migrations = list
	return migrations


func kit(latest: int = 3) -> Upsave:
	var upsave := Upsave.new()
	upsave.migrations = chain(latest)
	return upsave


func player() -> PlayerData:
	var data := PlayerData.new()
	data.name = "Ada"
	data.hp = 42
	data.inventory = [3, 1, 4]
	data.position = Vector2(1.5, -2)
	data.pet = PetData.new()
	data.pet.species = "cat"
	data.pet.lives = 7
	data.stats = {"speed": 1.25, "luck": 0.5}
	return data


func path(name: String = "slot1.sav") -> String:
	return dir.path_join(name)


## A file of version 1, written with the class of that version.
func save_v1() -> void:
	var old := OldPlayer.new()
	old.name = "Ada"
	old.hp = 30
	old.legacy_score = 999
	var result := kit(1).save(path(), old, {"slot_name": "Old"})
	check_eq(result.error, Upsave.OK, "saving version 1: %s" % result.message)


func test_save_and_load_the_latest_version() -> void:
	var upsave := kit()
	var result := upsave.save(path(), player(), {"slot_name": "Game 1"})
	check_eq(result.error, Upsave.OK, "save: %s" % result.message)

	result = upsave.load(path(), {})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	var data := result.data as PlayerData
	check(data != null, "the data is a PlayerData")
	if data == null:
		done()
		return
	check_eq(data.name, "Ada", "name")
	check_eq(data.hp, 42, "hp")
	check_eq(data.inventory, [3, 1, 4] as Array[int], "inventory")
	check_eq(data.inventory.get_typed_builtin(), TYPE_INT, "inventory stays typed")
	check_eq(data.position, Vector2(1.5, -2), "position")
	check(data.pet is PetData, "pet is a PetData")
	if data.pet is PetData:
		check_eq(data.pet.species, "cat", "pet.species")
		check_eq(data.pet.lives, 7, "pet.lives")
	check_eq(data.stats, {"speed": 1.25, "luck": 0.5}, "stats")
	check_eq(result.version, 3, "version")
	check_eq(result.meta.get("slot_name"), "Game 1", "slot_name")
	done()


func test_an_empty_optional_field_loads_as_null() -> void:
	var data := player()
	data.pet = null
	kit().save(path(), data, {})
	var result := kit().load(path(), {})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	if result.data != null:
		check_eq(result.data.pet, null, "pet")
	done()


func test_an_old_file_is_migrated_with_gdscript() -> void:
	save_v1()
	var result := kit().load(path(), {"allow_destructive": true})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	var data := result.data as PlayerData
	if data != null:
		check_eq(data.name, "Ada", "name")
		check_eq(data.hp, 30, "hp")
		check_eq(data.inventory, [] as Array[int], "inventory")
		check_eq(data.position, Vector2.ZERO, "position")
	check_eq(result.version, 1, "version of the file as read")
	check(FileAccess.file_exists(path() + ".v1.bak"), "backup of version 1")
	done()


func test_migrations_use_version_order_for_their_input_schemas() -> void:
	save_v1()
	var upsave := kit()
	var migrations: Array[SaveMigration] = upsave.migrations.migrations
	upsave.migrations.migrations = [migrations[0], migrations[2], migrations[1]]

	var result := upsave.load(path(), {"allow_destructive": true, "rewrite": true})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	var data := result.data as PlayerData
	check(data != null, "the data is a PlayerData")
	if data != null:
		check_eq(data.hp, 30, "hp from version 1")
		check_eq(data.inventory, [] as Array[int], "inventory from version 2")
	check_eq(upsave.read_meta(path()).version, 3, "version after the rewrite")
	check_eq(upsave.migrations.migrations[1].version, 3, "resource order is preserved")
	done()


func test_a_destructive_migration_needs_the_flag() -> void:
	save_v1()
	var before := FileAccess.get_file_as_bytes(path())
	var result := kit().load(path(), {})
	check_eq(result.error, Upsave.ERR_DESTRUCTIVE_MIGRATION_BLOCKED, "error")
	check_eq(result.destructive, [{"version": 3, "name": "drop_legacy"}], "blocked migrations")
	check(result.message != "", "a message")
	check(result.data == null, "no data")
	check_eq(FileAccess.get_file_as_bytes(path()), before, "file untouched")
	check(not FileAccess.file_exists(path() + ".v1.bak"), "no backup")
	done()


func test_rewrite_saves_the_migrated_file() -> void:
	save_v1()
	var result := kit().load(path(), {"allow_destructive": true, "rewrite": true})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	check_eq(kit().read_meta(path()).version, 3, "version after the rewrite")
	check_eq(kit().load(path(), {}).error, Upsave.OK, "loads without the flag")
	done()


func test_read_meta_reads_only_the_metadata() -> void:
	var meta := {
		"slot_name": "Game 1",
		"play_time_secs": 3725,
		"fields": {"level": "Forest"},
		"screenshot": PackedByteArray([1, 2, 3]),
	}
	kit().save(path(), player(), meta)
	# No migrations: the metadata does not need them.
	var result := Upsave.new().read_meta(path())
	check_eq(result.error, Upsave.OK, "read_meta: %s" % result.message)
	check_eq(result.meta.get("slot_name"), "Game 1", "slot_name")
	check_eq(result.meta.get("play_time_secs"), 3725, "play_time_secs")
	check_eq(result.meta.get("fields"), {"level": "Forest"}, "fields")
	check_eq(result.meta.get("screenshot"), PackedByteArray([1, 2, 3]), "screenshot")
	var now := int(Time.get_unix_time_from_system())
	check(abs(int(result.meta.get("saved_at", 0)) - now) < 60, "saved_at set to now")
	check_eq(result.version, 3, "version")
	check(result.data == null, "no data")
	done()


func test_saved_at_can_be_given() -> void:
	kit().save(path(), player(), {"saved_at": 1000})
	check_eq(kit().read_meta(path()).meta.get("saved_at"), 1000, "saved_at")
	done()


func test_a_corrupted_file_is_rejected() -> void:
	kit().save(path(), player(), {})
	var bytes := FileAccess.get_file_as_bytes(path())
	bytes[bytes.size() - 1] ^= 1
	var file := FileAccess.open(path(), FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()
	check_eq(kit().load(path(), {}).error, Upsave.ERR_DIGEST_MISMATCH, "error")
	done()


func test_a_missing_file_gives_err_io() -> void:
	var result := kit().load(path("missing.sav"), {})
	check_eq(result.error, Upsave.ERR_IO, "error")
	check(result.message != "", "a message")
	done()


func test_without_migrations_nothing_is_saved() -> void:
	var result := Upsave.new().save(path(), player(), {})
	check_eq(result.error, Upsave.ERR_MISSING_MIGRATION, "error")
	check(not FileAccess.file_exists(path()), "no file")
	done()


func test_data_of_another_schema_is_not_saved() -> void:
	var old := OldPlayer.new()
	var result := kit().save(path(), old, {})
	check_eq(result.error, Upsave.ERR_ENCODE, "error")
	check(result.message.contains("inventory"), "the message names the field: %s" % result.message)
	done()


func test_a_failing_migration_reports_its_version() -> void:
	save_v1()
	var migrations := chain(3)
	var broken: SaveMigration = load("res://tests/broken_migration.gd").new()
	broken.version = 2
	broken.name = "add_inventory"
	broken.schema = migrations.migrations[1].schema
	migrations.migrations[1] = broken
	var upsave := Upsave.new()
	upsave.migrations = migrations
	var result := upsave.load(path(), {"allow_destructive": true})
	check_eq(result.error, Upsave.ERR_MIGRATION_FAILED, "error")
	check(result.message.contains("2"), "the message names the version: %s" % result.message)
	done()


func test_a_newer_file_is_rejected() -> void:
	kit(3).save(path(), player(), {})
	check_eq(kit(2).load(path(), {}).error, Upsave.ERR_FUTURE_SCHEMA, "error")
	done()


func test_backups_are_rotated() -> void:
	var upsave := kit()
	upsave.backups = 2
	for i in 4:
		var data := player()
		data.hp = i
		upsave.save(path(), data, {})
	check_eq(upsave.load(path(), {}).data.hp, 3, "latest")
	check(FileAccess.file_exists(path() + ".bak1"), "bak1")
	check(FileAccess.file_exists(path() + ".bak2"), "bak2")
	check(not FileAccess.file_exists(path() + ".bak3"), "no bak3")
	done()


func test_max_payload_limits_the_load() -> void:
	kit().save(path(), player(), {})
	var upsave := kit()
	upsave.max_payload = 10
	check_eq(upsave.load(path(), {}).error, Upsave.ERR_PAYLOAD_TOO_LARGE, "error")
	done()


func test_every_compression_round_trips() -> void:
	for compression in [Upsave.COMPRESSION_NONE, Upsave.COMPRESSION_FAST, Upsave.COMPRESSION_SMALL]:
		var upsave := kit()
		upsave.compression = compression
		check_eq(upsave.save(path(), player(), {}).error, Upsave.OK, "save %d" % compression)
		var result := upsave.load(path(), {})
		check_eq(result.error, Upsave.OK, "load %d: %s" % [compression, result.message])
	done()


func test_the_chain_saved_as_a_resource_works() -> void:
	var file := dir.path_join("index.tres")
	check_eq(ResourceSaver.save(chain(3), file), OK, "ResourceSaver.save")
	var upsave := Upsave.new()
	upsave.migrations = load(file)
	save_v1()
	var result := upsave.load(path(), {"allow_destructive": true})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	done()


func test_a_struct_inside_an_enum_loads_as_its_class() -> void:
	var migration := SaveMigration.new()
	migration.version = 1
	migration.name = "init"
	migration.schema = JSON.stringify({
		"root": {"ref": "Holder"},
		"types": {
			"Holder": {"struct": [{"name": "choice", "type": {"ref": "Choice"}}]},
			"Choice": {"enum": [
				{"name": "Empty", "fields": []},
				{"name": "Pet", "fields": [{"name": "pet", "type": {"ref": "PetData"}}]},
			]},
			"PetData": {"struct": [
				{"name": "species", "type": "string"},
				{"name": "lives", "type": "i64"},
			]},
		},
	})
	var migrations := SaveMigrations.new()
	migrations.migrations = [migration] as Array[SaveMigration]
	var upsave := Upsave.new()
	upsave.migrations = migrations

	var holder := Holder.new()
	var pet := PetData.new()
	pet.species = "dog"
	holder.choice = {"variant": "Pet", "pet": pet}
	check_eq(upsave.save(path(), holder, {}).error, Upsave.OK, "save")
	var result := upsave.load(path(), {})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	if result.data is Holder:
		check_eq(result.data.choice.get("variant"), "Pet", "variant")
		check(result.data.choice.get("pet") is PetData, "the pet is a PetData")
	done()


func test_negative_settings_are_errors() -> void:
	kit().save(path(), player(), {})
	var upsave := kit()
	upsave.max_payload = -1
	var result := upsave.load(path(), {})
	check(result.error != Upsave.OK and result.error != Upsave.ERR_PAYLOAD_TOO_LARGE, "load: %d" % result.error)
	check(result.message.contains("max_payload"), "the message names the setting: %s" % result.message)
	upsave = kit()
	upsave.backups = -1
	result = upsave.save(path(), player(), {})
	check(result.error != Upsave.OK, "save")
	check(result.message.contains("backups"), "the message names the setting: %s" % result.message)
	done()


func corrupt(file_path: String) -> void:
	var bytes := FileAccess.get_file_as_bytes(file_path)
	bytes[bytes.size() - 1] ^= 1
	var file := FileAccess.open(file_path, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()


## Three saves with `hp` 0, 1 and 2: the file and two backups.
func three_saves() -> Upsave:
	var upsave := kit()
	upsave.backups = 2
	for hp in 3:
		var data := player()
		data.hp = hp
		upsave.save(path(), data, {})
	return upsave


func test_load_or_recover_loads_a_valid_file() -> void:
	var result := three_saves().load_or_recover(path(), {})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	check_eq(result.backup, 0, "the file itself")
	if result.data != null:
		check_eq(result.data.hp, 2, "hp")
	done()


func test_load_or_recover_uses_the_most_recent_valid_backup() -> void:
	var upsave := three_saves()
	corrupt(path())
	var result := upsave.load_or_recover(path(), {})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	check_eq(result.backup, 1, "backup")
	if result.data != null:
		check_eq(result.data.hp, 1, "hp")
	corrupt(path() + ".bak1")
	result = upsave.load_or_recover(path(), {})
	check_eq(result.backup, 2, "second backup")
	DirAccess.remove_absolute(path())
	check_eq(upsave.load_or_recover(path(), {}).backup, 2, "missing file")
	done()


func test_load_or_recover_does_not_roll_back_a_file_that_needs_the_flag() -> void:
	var upsave := three_saves()
	save_v1()
	var result := upsave.load_or_recover(path(), {})
	check_eq(result.error, Upsave.ERR_DESTRUCTIVE_MIGRATION_BLOCKED, "error")
	check(result.data == null, "no data from a backup")
	done()


func test_load_or_recover_reports_the_error_of_the_file() -> void:
	var upsave := three_saves()
	corrupt(path())
	corrupt(path() + ".bak1")
	corrupt(path() + ".bak2")
	check_eq(upsave.load_or_recover(path(), {}).error, Upsave.ERR_DIGEST_MISMATCH, "error")
	done()


func test_load_or_recover_does_not_rewrite_a_backup() -> void:
	var upsave := kit(1)
	upsave.backups = 2
	var old := OldPlayer.new()
	old.name = "Ada"
	upsave.save(path(), old, {})
	upsave.save(path(), old, {})
	corrupt(path())
	var bak1 := FileAccess.get_file_as_bytes(path() + ".bak1")
	var result := kit().load_or_recover(path(), {"allow_destructive": true, "rewrite": true})
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	check_eq(result.backup, 1, "from the backup")
	check_eq(FileAccess.get_file_as_bytes(path() + ".bak1"), bak1, "the backup is untouched")
	check(not FileAccess.file_exists(path() + ".bak1.v1.bak"), "no backup of the backup")
	done()


func test_load_or_recover_does_not_roll_back_a_file_it_cannot_back_up() -> void:
	var upsave := kit(1)
	upsave.backups = 2
	var old := OldPlayer.new()
	old.name = "Ada"
	upsave.save(path(), old, {})
	upsave.save(path(), old, {})
	# A folder in place of the version backup makes its write fail.
	DirAccess.make_dir_recursive_absolute(path() + ".v1.bak")
	var result := kit().load_or_recover(path(), {"allow_destructive": true})
	check_eq(result.error, Upsave.ERR_IO, "error of the write")
	check_eq(result.backup, 0, "not from a backup")
	check(result.data == null, "no data from a backup")
	done()


func test_direct_binary_save_matches_value_path_bytes() -> void:
	# Migrating v1 -> v3 with `rewrite` encodes through `Value`; `save()` encodes directly.
	var meta := {
		"slot_name": "Game 1",
		"saved_at": 1700000000,
		"play_time_secs": 123,
		"fields": {"zone": "Keep"},
		"screenshot": PackedByteArray([0, 127, 255, 42]),
	}
	for compression in [Upsave.COMPRESSION_NONE, Upsave.COMPRESSION_FAST, Upsave.COMPRESSION_SMALL]:
		var old := OldPlayer.new()
		old.name = "Ada"
		old.hp = 30
		old.legacy_score = 999
		var v1 := kit(1)
		v1.compression = compression
		v1.backups = 0
		var via_value := path("via_value_%d.sav" % compression)
		check_eq(v1.save(via_value, old, meta).error, Upsave.OK, "save v1")
		var v3 := kit(3)
		v3.compression = compression
		v3.backups = 0
		var migrated := v3.load(via_value, {"allow_destructive": true, "rewrite": true})
		check_eq(migrated.error, Upsave.OK, "rewrite %d: %s" % [compression, migrated.message])
		var direct := path("direct_%d.sav" % compression)
		check_eq(v3.save(direct, migrated.data, meta).error, Upsave.OK, "direct save %d" % compression)
		check_eq(
			FileAccess.get_file_as_bytes(direct),
			FileAccess.get_file_as_bytes(via_value),
			"bytes identical for compression %d" % compression,
		)
	# Also verify every schema type in `TypedData` (vectors, enums, unsorted maps, options, etc.).
	var json_tests: Object = load("res://tests/test_json.gd").new()
	var t_v1: Upsave = json_tests.typed_kit()
	t_v1.backups = 0
	var t_schema: String = t_v1.migrations.migrations[0].schema
	var id_script := GDScript.new()
	id_script.source_code = "extends SaveMigration\nfunc migrate(old: Dictionary) -> Dictionary:\n\treturn old\n"
	id_script.reload()
	var m2: SaveMigration = id_script.new()
	m2.version = 2
	m2.name = "identity"
	m2.schema = t_schema
	var t_v2 := Upsave.new()
	t_v2.backups = 0
	t_v2.migrations = SaveMigrations.new()
	t_v2.migrations.migrations = [t_v1.migrations.migrations[0], m2] as Array[SaveMigration]
	var t_data: TypedData = json_tests.typed_data()
	var t_via_value := path("typed_via_value.sav")
	var t_direct := path("typed_direct.sav")
	check_eq(t_v1.save(t_via_value, t_data, meta).error, Upsave.OK, "save typed v1")
	check_eq(t_v2.load(t_via_value, {"rewrite": true}).error, Upsave.OK, "rewrite typed v1->v2")
	check_eq(t_v2.save(t_direct, t_data, meta).error, Upsave.OK, "direct save typed v2")
	check_eq(
		FileAccess.get_file_as_bytes(t_direct),
		FileAccess.get_file_as_bytes(t_via_value),
		"TypedData bytes identical across direct and Value paths",
	)
	done()


func test_direct_binary_save_checks_ranges_and_variants() -> void:
	var json_tests: Object = load("res://tests/test_json.gd").new()
	var upsave: Upsave = json_tests.typed_kit()
	upsave.backups = 0
	var data: TypedData = json_tests.typed_data()
	data.bytes = [256] as Array[int]
	check_eq(upsave.save(path("bad_u8.sav"), data, {}).error, Upsave.ERR_ENCODE, "u8 > 255")
	data.bytes = [-1] as Array[int]
	check_eq(upsave.save(path("neg_u8.sav"), data, {}).error, Upsave.ERR_ENCODE, "u8 < 0")
	data.bytes = [1] as Array[int]
	data.choices = [{"variant": "Unknown"}] as Array[Dictionary]
	check_eq(upsave.save(path("bad_var.sav"), data, {}).error, Upsave.ERR_ENCODE, "unknown variant")
	data.choices = [{}] as Array[Dictionary]
	check_eq(upsave.save(path("no_var.sav"), data, {}).error, Upsave.ERR_ENCODE, "missing variant")
	done()


func test_direct_binary_error_paths_match_value_path() -> void:
	# Compare direct binary error messages against the Value path (JSON) on list, enum, and map errors.
	var data_script := GDScript.new()
	data_script.source_code = (
		"extends SaveData\n"
		+ "@export var bytes: Array[int] = [1]\n"
		+ "@export var scores: Dictionary[int, int] = {1: 2}\n"
		+ "@export var choices: Array[Dictionary] = [{\"variant\": \"One\", \"0\": 3}]\n"
	)
	data_script.reload()
	var migration := SaveMigration.new()
	migration.version = 1
	migration.name = "init"
	migration.schema = JSON.stringify({
		"root": {"ref": "ErrData"},
		"types": {
			"ErrData": {"struct": [
				{"name": "bytes", "type": {"list": "u8"}},
				{"name": "scores", "type": {"map": ["u8", "u8"]}},
				{"name": "choices", "type": {"list": {"ref": "Choice"}}},
			]},
			"Choice": {"enum": [
				{"name": "One", "fields": [{"name": "0", "type": "u8"}]},
			]},
		},
	})
	var migrations := SaveMigrations.new()
	migrations.migrations = [migration] as Array[SaveMigration]
	var bin := Upsave.new()
	bin.migrations = migrations
	bin.backups = 0
	var js := Upsave.new()
	js.migrations = migrations
	js.format = Upsave.FORMAT_JSON
	js.backups = 0

	# List element path: bytes.0: ...
	var d_list: SaveData = data_script.new()
	d_list.bytes = [256] as Array[int]
	var r_bin := bin.save(path("err_list_bin.sav"), d_list, {})
	var r_js := js.save(path("err_list_js.sav"), d_list, {})
	check_eq(r_bin.error, Upsave.ERR_ENCODE, "list error code")
	check_eq(r_bin.message, r_js.message, "list error path")
	check(r_bin.message.contains("bytes.0:"), "list uses dot separator: %s" % r_bin.message)

	# Enum variant field path: choices.0.One.0: ...
	var d_enum: SaveData = data_script.new()
	d_enum.choices = [{"variant": "One", "0": 256}] as Array[Dictionary]
	r_bin = bin.save(path("err_enum_bin.sav"), d_enum, {})
	r_js = js.save(path("err_enum_js.sav"), d_enum, {})
	check_eq(r_bin.error, Upsave.ERR_ENCODE, "enum error code")
	check_eq(r_bin.message, r_js.message, "enum error path")
	check(r_bin.message.contains("choices.0.One.0:"), "enum includes variant: %s" % r_bin.message)

	# Map key path: scores.key 0: ...
	var d_key: SaveData = data_script.new()
	d_key.scores = {256: 1} as Dictionary[int, int]
	r_bin = bin.save(path("err_key_bin.sav"), d_key, {})
	r_js = js.save(path("err_key_js.sav"), d_key, {})
	check_eq(r_bin.error, Upsave.ERR_ENCODE, "map key error code")
	check_eq(r_bin.message, r_js.message, "map key error path")
	check(r_bin.message.contains("scores.key 0:"), "map key path: %s" % r_bin.message)

	# Map value path: scores.0: ...
	var d_val: SaveData = data_script.new()
	d_val.scores = {1: 256} as Dictionary[int, int]
	r_bin = bin.save(path("err_val_bin.sav"), d_val, {})
	r_js = js.save(path("err_val_js.sav"), d_val, {})
	check_eq(r_bin.error, Upsave.ERR_ENCODE, "map value error code")
	check_eq(r_bin.message, r_js.message, "map value error path")
	check(r_bin.message.contains("scores.0:"), "map value path: %s" % r_bin.message)
	done()


func test_direct_binary_typed_enums_maps_and_unicode_match_value_path() -> void:
	# Covers typed and untyped enum dicts, maps, non-ASCII UTF-8, and invalid UTF-8 replacement chars.
	var json_tests: Object = load("res://tests/test_json.gd").new()
	var t_v1: Upsave = json_tests.typed_kit()
	t_v1.backups = 0
	var t_schema: String = t_v1.migrations.migrations[0].schema
	var id_script := GDScript.new()
	id_script.source_code = "extends SaveMigration\nfunc migrate(old: Dictionary) -> Dictionary:\n\treturn old\n"
	id_script.reload()
	var m2: SaveMigration = id_script.new()
	m2.version = 2
	m2.name = "identity"
	m2.schema = t_schema
	var t_v2 := Upsave.new()
	t_v2.backups = 0
	t_v2.migrations = SaveMigrations.new()
	t_v2.migrations.migrations = [t_v1.migrations.migrations[0], m2] as Array[SaveMigration]

	var invalid_utf8 := PackedByteArray([0xFF, 0xFE, 0x80, 0xC0, 0xAF]).get_string_from_utf8()
	var data: TypedData = json_tests.typed_data()
	data.text = "ascii café 日本語 🎮 " + invalid_utf8 + "\uFFFD"
	data.tag = StringName("tag_Ω_" + invalid_utf8)
	data.names = {10: "Ω", -5: "日本語", 0: "bad:" + invalid_utf8} as Dictionary[int, String]
	var untyped_enum: Dictionary = {"variant": "Two", "0": 7, "1": "untyped 🌍 " + invalid_utf8}
	var typed_enum: Dictionary[String, String] = {"variant": "Empty"}
	var typed_var_enum: Dictionary[String, Variant] = {"variant": "Two", "0": 9, "1": "typed 🚀"}
	data.choices = [untyped_enum, typed_enum, typed_var_enum] as Array[Dictionary]

	var meta := {"slot_name": "Edge", "saved_at": 1700000000}
	var via_value := path("edge_value.sav")
	var direct := path("edge_direct.sav")
	check_eq(t_v1.save(via_value, data, meta).error, Upsave.OK, "save v1")
	check_eq(t_v2.load(via_value, {"rewrite": true}).error, Upsave.OK, "rewrite v1->v2 via Value")
	check_eq(t_v2.save(direct, data, meta).error, Upsave.OK, "direct save v2")
	check_eq(
		FileAccess.get_file_as_bytes(direct),
		FileAccess.get_file_as_bytes(via_value),
		"TypedData direct bytes match Value path for typed/untyped enums, maps, and Unicode",
	)
	var loaded := t_v2.load(direct, {})
	check_eq(loaded.error, Upsave.OK, "load back")
	if loaded.data != null:
		check_eq(loaded.data.text, data.text, "text round-trip")
		check_eq(loaded.data.tag, data.tag, "tag round-trip")
		check_eq(loaded.data.names, data.names, "names map round-trip")
		check_eq(loaded.data.choices.size(), 3, "choices round-trip")

	# Also verify string-keyed map with unsorted non-ASCII & invalid UTF-8 keys on PlayerData.
	var p := player()
	p.stats = {"zeta": 1.0, "alpha": 2.0, "clé": 3.0, invalid_utf8: 4.0}
	var p_v1 := kit(1)
	p_v1.backups = 0
	var p_v3 := kit(3)
	p_v3.backups = 0
	var p_via_value := path("player_unicode_value.sav")
	var p_direct := path("player_unicode_direct.sav")
	var p_old := OldPlayer.new()
	p_old.name = "日本語 🎮 " + invalid_utf8
	p_old.hp = 10
	p_old.legacy_score = 1
	check_eq(p_v1.save(p_via_value, p_old, meta).error, Upsave.OK, "save unicode v1")
	var p_mig := p_v3.load(p_via_value, {"allow_destructive": true, "rewrite": true})
	check_eq(p_mig.error, Upsave.OK, "rewrite unicode v1->v3")
	check_eq(p_v3.save(p_direct, p_mig.data, meta).error, Upsave.OK, "direct unicode v3")
	check_eq(
		FileAccess.get_file_as_bytes(p_direct),
		FileAccess.get_file_as_bytes(p_via_value),
		"PlayerData unicode bytes match Value path",
	)
	check_eq(p_v3.save(p_direct, p, meta).error, Upsave.OK, "save unicode string map")
	check_eq(p_v3.load(p_direct, {}).data.stats, p.stats, "unicode string map round-trip")

	# Missing vs null "variant" on untyped and typed enum dicts still fail cleanly.
	data.choices = [{}] as Array[Dictionary]
	var r_missing := t_v2.save(path("missing_var.sav"), data, {})
	check_eq(r_missing.error, Upsave.ERR_ENCODE, "untyped missing variant")
	check(r_missing.message.contains("missing the key variant"), "missing message: %s" % r_missing.message)
	data.choices = [{"variant": null}] as Array[Dictionary]
	var r_null := t_v2.save(path("null_var.sav"), data, {})
	check_eq(r_null.error, Upsave.ERR_ENCODE, "untyped null variant")
	check(r_null.message.contains("has no variant"), "null variant message: %s" % r_null.message)
	var empty_typed: Dictionary[String, String] = {}
	data.choices = [empty_typed] as Array[Dictionary]
	var r_tmissing := t_v2.save(path("typed_missing_var.sav"), data, {})
	check_eq(r_tmissing.error, Upsave.ERR_ENCODE, "typed missing variant")
	done()
