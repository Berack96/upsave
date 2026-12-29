extends TestCase

const Chain := preload("res://tests/test_upsave.gd")
const COMPRESSIONS := [Upsave.COMPRESSION_NONE, Upsave.COMPRESSION_FAST, Upsave.COMPRESSION_SMALL]

var chain := Chain.new()


func kit(latest: int = 3, compression: int = Upsave.COMPRESSION_NONE) -> Upsave:
	var upsave := chain.kit(latest)
	upsave.format = Upsave.FORMAT_JSON
	upsave.compression = compression
	return upsave


func with_key(upsave: Upsave) -> Upsave:
	var key := PackedByteArray()
	key.resize(32)
	upsave.keys = {1: key}
	upsave.key_id = 1
	return upsave


func path() -> String:
	return dir.path_join("slot1.sav")


func save(upsave: Upsave, hp: int = 42) -> void:
	var data := chain.player()
	data.hp = hp
	var result := upsave.save(path(), data, {"slot_name": "Game 1"})
	check_eq(result.error, Upsave.OK, "save: %s" % result.message)


func save_v1(upsave: Upsave) -> void:
	var old := OldPlayer.new()
	old.name = "Ada"
	old.hp = 30
	var result := upsave.save(path(), old, {})
	check_eq(result.error, Upsave.OK, "save version 1: %s" % result.message)


func check_hp(result: UpsaveResult, hp: int, message: String) -> void:
	check_eq(result.error, Upsave.OK, "%s: %s" % [message, result.message])
	if result.data != null:
		check_eq(result.data.hp, hp, "%s: hp" % message)


func write(file_path: String, bytes: PackedByteArray) -> void:
	var file := FileAccess.open(file_path, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()


## Damages the middle of the file.
func corrupt(file_path: String) -> void:
	var bytes := FileAccess.get_file_as_bytes(file_path)
	bytes[bytes.size() / 2] ^= 1
	write(file_path, bytes)


## The kit of `TypedData`, whose schema also has types no GDScript class gives.
func typed_kit() -> Upsave:
	var types := {
		"big": "i64", "small": "i64", "decimal": "f64", "single": "f32", "flag": "bool",
		"text": "string", "tag": "string_name", "bytes": {"list": "u8"},
		"names": {"map": ["i64", "string"]}, "vector2": "vector2", "vector3": "vector3",
		"vector4": "vector4", "color": "color", "rect": "rect2", "rotation": "quaternion",
		"pet": {"option": {"ref": "PetData"}}, "pets": {"list": {"ref": "PetData"}},
		"choices": {"list": {"ref": "Choice"}},
	}
	var fields := types.keys().map(func(name: String) -> Dictionary:
		return {"name": name, "type": types[name]})
	var migration := SaveMigration.new()
	migration.version = 1
	migration.name = "init"
	migration.schema = JSON.stringify({
		"root": {"ref": "TypedData"},
		"types": {
			"TypedData": {"struct": fields},
			"PetData": {"struct": [
				{"name": "species", "type": "string"}, {"name": "lives", "type": "i64"},
			]},
			"Choice": {"enum": [
				{"name": "Empty", "fields": []},
				{"name": "One", "fields": [{"name": "0", "type": "i64"}]},
				{"name": "Two", "fields": [
					{"name": "0", "type": "i64"}, {"name": "1", "type": "string"},
				]},
				{"name": "Named", "fields": [{"name": "at", "type": "vector2"}]},
			]},
		},
	})
	var upsave := Upsave.new()
	upsave.migrations = SaveMigrations.new()
	upsave.migrations.migrations = [migration] as Array[SaveMigration]
	return upsave


func typed_data() -> TypedData:
	var data := TypedData.new()
	data.big = 9223372036854775807
	data.small = -9007199254740993
	data.decimal = 0.1 + 0.2
	data.single = Vector2(0.1, 0).x
	data.flag = true
	data.text = "Città \"di\"\n\\ 漢字 🐈"
	data.tag = &"boss"
	data.bytes = [0, 1, 127, 128, 255] as Array[int]
	data.names = {10: "ten", 2: "two", -3: "minus three"} as Dictionary[int, String]
	data.vector2 = Vector2(0.1, -2.7)
	data.vector3 = Vector3(1e-7, 3.3333333, 1e20)
	data.vector4 = Vector4(1.1, 2.2, 3.3, 4.4)
	data.color = Color(0.1, 0.2, 0.3, 0.4)
	data.rect = Rect2(1.5, 2.6, 3.7, 4.8)
	data.rotation = Quaternion(0.1, 0.2, 0.3, 0.9)
	var pet := PetData.new()
	pet.species = "cat"
	pet.lives = 7
	data.pets = [pet, pet] as Array[PetData]
	data.choices = [
		{"variant": "Empty"}, {"variant": "One", "0": 5}, {"variant": "Two", "0": 5, "1": "x"},
		{"variant": "Named", "at": Vector2(0.3, 0.7)},
	] as Array[Dictionary]
	return data


## The exported properties, with the nested objects as dictionaries. `var_to_bytes` of them also
## tells apart types and the last bit of floats.
func plain(value: Variant) -> Variant:
	if value is Array:
		return value.map(plain)
	if not value is Object:
		return value
	var result := {}
	for property: Dictionary in value.get_property_list():
		if property["usage"] & PROPERTY_USAGE_SCRIPT_VARIABLE:
			result[property["name"]] = plain(value.get(property["name"]))
	return result


func test_the_same_state_comes_back_from_binary_and_json() -> void:
	var data := typed_data()
	var floats := RandomNumberGenerator.new()
	floats.seed = 1
	for i in 200:
		data.decimal = floats.randf() * pow(10.0, floats.randi_range(-30, 30))
		data.single = Vector2(data.decimal, 0).x
		data.vector2 = Vector2(floats.randf(), -floats.randf())
		data.pet = data.pets[0] if i % 2 else null
		for format in [Upsave.FORMAT_BINARY, Upsave.FORMAT_JSON]:
			var upsave := typed_kit()
			upsave.format = format
			upsave.compression = COMPRESSIONS[i % 3]
			upsave.backups = 0
			var result := upsave.save(path(), data, {"screenshot": PackedByteArray([0, 128, 255])})
			check_eq(result.error, Upsave.OK, "save in format %d: %s" % [format, result.message])
			result = typed_kit().load(path(), {})
			check_eq(result.error, Upsave.OK, "load in format %d: %s" % [format, result.message])
			if result.data == null:
				continue
			var loaded: Dictionary = plain(result.data)
			var expected: Dictionary = plain(data)
			for name in expected:
				# The file has the keys of a map in order.
				if name == "names":
					check_eq(loaded[name], expected[name], "names in format %d" % format)
					check_eq(loaded[name].keys(), [-3, 2, 10], "order in format %d" % format)
				else:
					check_eq(var_to_bytes(loaded[name]), var_to_bytes(expected[name]),
						"%s in format %d: %s" % [name, format, loaded[name]])
			check_eq(result.meta["screenshot"], PackedByteArray([0, 128, 255]), "screenshot")
	done()


func test_an_uncompressed_json_save_is_readable_text() -> void:
	save(kit())
	var doc: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(path()))
	check_eq(doc["meta"]["slot_name"], "Game 1", "slot_name")
	check_eq(doc["upsave"]["schema_version"], 3.0, "schema_version")
	check_eq(doc["data"], {
		"name": "Ada", "hp": 42.0, "inventory": [3.0, 1.0, 4.0], "position": [1.5, -2.0],
		"pet": {"species": "cat", "lives": 7.0}, "stats": {"speed": 1.25, "luck": 0.5},
	}, "data")
	done()


func test_the_format_is_read_from_the_file() -> void:
	save(chain.kit())
	check_eq(FileAccess.get_file_as_bytes(path()).slice(0, 4), "UPSV".to_ascii_buffer(), "binary by default")
	check_hp(kit().load(path(), {}), 42, "a binary file with FORMAT_JSON")
	for compression in COMPRESSIONS:
		save(kit(3, compression))
		check_hp(chain.kit().load(path(), {}), 42, "a JSON file with FORMAT_BINARY")
		check_eq(chain.kit().verify(path()).error, Upsave.OK, "verify")
	done()


func test_an_unknown_format_is_an_error() -> void:
	var upsave := kit()
	upsave.format = 9
	var result := upsave.save(path(), chain.player(), {})
	check_eq(result.error, Upsave.ERR_ENCODE, "error")
	check(result.message.contains("format"), "the message names the setting: %s" % result.message)
	check(not FileAccess.file_exists(path()), "no file")
	done()


func test_a_number_json_cannot_hold_is_not_saved() -> void:
	save(kit())
	var before := FileAccess.get_file_as_bytes(path())
	var data := chain.player()
	for number: float in [INF, -INF, NAN]:
		data.stats = {"speed": number}
		var result := kit().save(path(), data, {})
		check_eq(result.error, Upsave.ERR_ENCODE, "error")
		check(result.message.contains("stats"), "the message names the field: %s" % result.message)
	check_eq(FileAccess.get_file_as_bytes(path()), before, "file untouched")
	var typed := typed_data()
	typed.single = 1e300
	var upsave := typed_kit()
	upsave.format = Upsave.FORMAT_JSON
	check_eq(upsave.save(path(), typed, {}).error, Upsave.ERR_ENCODE, "too large for f32")
	done()


func test_an_old_json_file_is_migrated() -> void:
	for compression in COMPRESSIONS:
		save_v1(kit(1, compression))
		var old := FileAccess.get_file_as_bytes(path())
		check_eq(chain.kit().load(path(), {}).error, Upsave.ERR_DESTRUCTIVE_MIGRATION_BLOCKED, "blocked")
		# The file keeps its format and compression, whatever the settings.
		var result := chain.kit().load(path(), {"allow_destructive": true, "rewrite": true})
		check_hp(result, 30, "load")
		check_eq(result.version, 1, "version of the file as read")
		check_eq(FileAccess.get_file_as_bytes(path() + ".v1.bak"), old, "backup of version 1")
		var after := chain.kit().read_meta(path())
		check_eq(after.version, 3, "version after the rewrite")
		check_eq(after.header["format"], "json", "format after the rewrite")
		check_eq(after.header["compression"], ["none", "fast", "small"][compression], "compression")
		check_hp(chain.kit().load(path(), {}), 30, "load after the rewrite")
	done()


func test_migrate_folder_migrates_json_saves() -> void:
	for compression in COMPRESSIONS:
		save_v1(kit(1, compression))
		DirAccess.rename_absolute(path(), dir.path_join("old%d.sav" % compression))
	save(kit())
	write(dir.path_join("other.json"), '{"volume": 1}'.to_utf8_buffer())
	write(dir.path_join("broken.json"), "{not json".to_utf8_buffer())
	write(dir.path_join("notes.txt"), "notes".to_utf8_buffer())
	save_v1(kit(1))
	corrupt(path())
	DirAccess.rename_absolute(path(), dir.path_join("damaged.sav"))
	for dry_run in [true, false]:
		var report := chain.kit().migrate_folder(dir, {"allow_destructive": true, "dry_run": dry_run}).report
		check_eq(report["migrated"].size(), 3, "migrated: %s" % report["text"])
		check_eq(report["failed"].keys(), [ProjectSettings.globalize_path(dir.path_join("damaged.sav"))], "failed: %s" % report["text"])
	for compression in COMPRESSIONS:
		check_eq(chain.kit().read_meta(dir.path_join("old%d.sav" % compression)).version, 3, "version")
	done()


func test_load_or_recover_uses_a_json_backup() -> void:
	for compression in COMPRESSIONS:
		var upsave := kit(3, compression)
		save(upsave, 1)
		save(upsave, 2)
		var good := FileAccess.get_file_as_bytes(path())
		check_eq(upsave.load_or_recover(path(), {}).backup, 0, "the file itself")
		for bad: PackedByteArray in [good.slice(0, good.size() / 2), good.slice(0, 5), PackedByteArray()]:
			write(path(), bad)
			var result := upsave.load_or_recover(path(), {})
			check_hp(result, 1, "truncated at %d, compression %d" % [bad.size(), compression])
			check_eq(result.backup, 1, "backup")
		for at in range(4, good.size()):
			var bad := good.duplicate()
			bad[at] ^= 0x55
			write(path(), bad)
			var result := upsave.load_or_recover(path(), {})
			check_eq(result.error, Upsave.OK, "byte %d changed, compression %d" % [at, compression])
	done()


func test_read_meta_and_save_meta_work_on_json() -> void:
	var meta := {"slot_name": "Renamed", "fields": {"level": "Forest"}, "screenshot": PackedByteArray([1, 255])}
	for compression in COMPRESSIONS:
		save(kit(3, compression))
		var result := Upsave.new().save_meta(path(), meta)
		check_eq(result.error, Upsave.OK, "save_meta: %s" % result.message)
		result = Upsave.new().read_meta(path())
		check_eq(result.error, Upsave.OK, "read_meta: %s" % result.message)
		check_eq(result.header["format"], "json", "format")
		check_eq(result.header["compression"], ["none", "fast", "small"][compression], "compression")
		for key in meta:
			check_eq(result.meta[key], meta[key], key)
		check_hp(chain.kit().load(path(), {}), 42, "load")
	done()


func test_slots_work_on_json_files() -> void:
	var slots := SaveSlots.new(dir.path_join("slots"), kit())
	for hp in [1, 2]:
		var data := chain.player()
		data.hp = hp
		check_eq(slots.save("one", data, {"slot_name": "First"}).error, Upsave.OK, "save")
	check_eq(slots.list().size(), 1, "slots")
	check_eq(slots.list()[0]["meta"]["slot_name"], "First", "slot_name")
	check_hp(slots.load("one"), 2, "load")
	corrupt(slots.path("one"))
	check_hp(slots.load("one"), 1, "load from the backup")
	done()


func test_json_works_encrypted() -> void:
	for compression in COMPRESSIONS:
		var upsave := with_key(kit(3, compression))
		save(upsave)
		var bytes := FileAccess.get_file_as_bytes(path())
		check_eq(bytes.slice(0, 4), "UPSV".to_ascii_buffer(), "the container")
		check_eq([bytes[5] & 4, bytes[6]], [4, 1], "encrypted, in JSON")
		check_eq(upsave.read_meta(path()).header["format"], "json", "format")
		check_hp(with_key(chain.kit()).load(path(), {}), 42, "load")
		check_eq(chain.kit().load(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "without the key")
		check_eq(upsave.save_meta(path(), {"slot_name": "Renamed"}).error, Upsave.OK, "save_meta")
		check_hp(upsave.load_or_recover(path(), {}), 42, "load after save_meta")

		save_v1(with_key(kit(1, compression)))
		var options := {"allow_destructive": true, "rewrite": true}
		check_hp(with_key(chain.kit()).load(path(), options), 30, "migrated")
		check_eq(upsave.read_meta(path()).header["format"], "json", "format after the rewrite")
		check_hp(upsave.load(path(), {}), 30, "load after the rewrite")
	done()


func test_a_json_file_in_clear_loads_with_keys_and_a_rewrite_encrypts_it() -> void:
	save_v1(kit(1))
	var upsave := with_key(chain.kit())
	check_hp(upsave.load(path(), {"allow_destructive": true, "rewrite": true}), 30, "load")
	check_eq(chain.kit().load(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "encrypted")
	check_eq(upsave.read_meta(path()).header["format"], "json", "format")
	check_hp(upsave.load(path(), {}), 30, "load after the rewrite")
	done()


## Copies a file of `tests/golden`, written when the JSON documents had version 1.
func old_file(name: String) -> void:
	var golden := ProjectSettings.globalize_path("res://").path_join("../golden").path_join(name)
	var bytes := FileAccess.get_file_as_bytes(golden)
	check(not bytes.is_empty(), "%s is there" % name)
	write(path(), bytes)


func container_version(file_path: String) -> int:
	return JSON.parse_string(FileAccess.get_file_as_string(file_path))["upsave"]["container_version"]


func test_files_with_the_screenshot_as_a_list_still_load() -> void:
	var screenshot := PackedByteArray(range(256))
	old_file("v1-godot-lz4.sav")
	var result := kit().load(path(), {})
	check_hp(result, 42, "current schema")
	check_eq(result.data.stats, {"speed": 1.0 / 3.0, "luck": 0.00039430133835633677}, "stats")
	check_eq(result.meta["screenshot"], screenshot, "screenshot")
	check_eq(kit().verify(path()).error, Upsave.OK, "verify")

	old_file("v1-godot-old.sav")
	var old := FileAccess.get_file_as_bytes(path())
	check_eq(container_version(path()), 1, "version of the golden file")
	check_eq(kit().read_meta(path()).meta["screenshot"], screenshot, "read_meta")
	check_hp(kit().load(path(), {"allow_destructive": true, "rewrite": true}), 30, "migrated")
	check_eq(FileAccess.get_file_as_bytes(path() + ".v1.bak"), old, "backup")
	check_eq(container_version(path()), 2, "version after the rewrite")
	check(FileAccess.get_file_as_string(path()).contains(Marshalls.raw_to_base64(screenshot)), "base64")
	result = kit().load(path(), {})
	check_hp(result, 30, "load after the rewrite")
	check_eq(result.meta["screenshot"], screenshot, "screenshot after the rewrite")

	old_file("v1-godot-lz4.sav")
	var upsave := kit()
	upsave.backups = 1
	save(upsave, 7)
	write(path(), "{".to_utf8_buffer())
	check_hp(upsave.load_or_recover(path(), {}), 42, "recovered from the backup")
	done()


func test_max_payload_limits_a_json_file() -> void:
	save(kit())
	var upsave := kit()
	upsave.max_payload = 10
	check_eq(upsave.load(path(), {}).error, Upsave.ERR_PAYLOAD_TOO_LARGE, "error")
	done()
