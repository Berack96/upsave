extends TestCase

const Chain := preload("res://tests/test_upsave.gd")

var chain := Chain.new()


func key(byte: int) -> PackedByteArray:
	var bytes := PackedByteArray()
	bytes.resize(32)
	bytes.fill(byte)
	return bytes


func kit(keys: Dictionary, key_id: int, latest: int = 3) -> Upsave:
	var upsave := chain.kit(latest)
	upsave.keys = keys
	upsave.key_id = key_id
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


## The `key_id` of the header, or -1 if the file is not encrypted.
func key_id_of(file: String) -> int:
	var bytes := FileAccess.get_file_as_bytes(file)
	return bytes[7] if bytes[5] & 4 else -1


func flip(file_path: String, at: int) -> void:
	var bytes := FileAccess.get_file_as_bytes(file_path)
	bytes[at] ^= 1
	var file := FileAccess.open(file_path, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()


func test_an_encrypted_save_round_trips() -> void:
	for compression in [Upsave.COMPRESSION_NONE, Upsave.COMPRESSION_FAST, Upsave.COMPRESSION_SMALL]:
		var upsave := kit({7: key(1)}, 7)
		upsave.compression = compression
		save(upsave)
		check_eq(key_id_of(path()), 7, "key_id in the file")
		check_hp(upsave.load(path(), {}), 42, "compression %d" % compression)
	done()


func test_a_wrong_or_missing_key_gives_decrypt_failed() -> void:
	save(kit({1: key(1)}, 1))
	for upsave: Upsave in [kit({1: key(2)}, 1), kit({2: key(1)}, 2), chain.kit()]:
		var result := upsave.load(path(), {})
		check_eq(result.error, Upsave.ERR_DECRYPT_FAILED, "error with keys %s" % upsave.keys)
		check(result.data == null, "no data")
	done()


func test_a_file_of_an_old_key_is_saved_again_with_the_new_one() -> void:
	save(kit({1: key(1)}, 1))
	var both := kit({1: key(1), 2: key(2)}, 2)
	var result := both.load(path(), {})
	check_hp(result, 42, "load with the old key")
	check_eq(both.save(path(), result.data, result.meta).error, Upsave.OK, "save again")
	check_eq(key_id_of(path()), 2, "key_id in the file")
	check_hp(kit({2: key(2)}, 2).load(path(), {}), 42, "load with only the new key")
	check_eq(kit({1: key(1)}, 1).load(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "old key")
	done()


func test_altered_metadata_is_rejected() -> void:
	var upsave := kit({1: key(1)}, 1)
	save(upsave)
	# The metadata starts at 58 with the length of `slot_name`, then its text.
	flip(path(), 59)
	check_eq(upsave.read_meta(path()).meta.get("slot_name"), "Fame 1", "the altered name")
	check_eq(upsave.load(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "load")
	check_eq(upsave.save_meta(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "save_meta")
	done()


func test_a_file_in_clear_loads_with_keys() -> void:
	save(chain.kit())
	var upsave := kit({1: key(1)}, 1)
	check_hp(upsave.load(path(), {}), 42, "load")
	check_hp(upsave.load_or_recover(path(), {}), 42, "load_or_recover")
	done()


func test_read_meta_needs_no_key() -> void:
	save(kit({1: key(1)}, 1))
	var result := Upsave.new().read_meta(path())
	check_eq(result.error, Upsave.OK, "read_meta: %s" % result.message)
	check_eq(result.meta.get("slot_name"), "Game 1", "slot_name")
	check_eq(result.version, 3, "version")
	done()


func test_save_meta_keeps_an_encrypted_file_loadable() -> void:
	save(kit({1: key(1)}, 1))
	var upsave := kit({1: key(1), 2: key(2)}, 2)
	var result := upsave.save_meta(path(), {"slot_name": "Renamed"})
	check_eq(result.error, Upsave.OK, "save_meta: %s" % result.message)
	check_eq(key_id_of(path()), 2, "encrypted with the current key")
	result = upsave.load(path(), {})
	check_hp(result, 42, "load")
	check_eq(result.meta.get("slot_name"), "Renamed", "slot_name")

	var before := FileAccess.get_file_as_bytes(path())
	for other: Upsave in [kit({2: key(9)}, 2), chain.kit()]:
		check_eq(other.save_meta(path(), {}).error, Upsave.ERR_DECRYPT_FAILED, "without the key")
	check_eq(FileAccess.get_file_as_bytes(path()), before, "file untouched")
	done()


func test_save_meta_leaves_a_file_in_clear_in_clear() -> void:
	save(chain.kit())
	for upsave: Upsave in [chain.kit(), kit({1: key(1)}, 1)]:
		check_eq(upsave.save_meta(path(), {"slot_name": "Renamed"}).error, Upsave.OK, "save_meta")
		check_eq(key_id_of(path()), -1, "not encrypted")
	var result := chain.kit().load(path(), {})
	check_hp(result, 42, "load")
	check_eq(result.meta.get("slot_name"), "Renamed", "slot_name")
	done()


func test_load_or_recover_uses_an_encrypted_backup() -> void:
	var upsave := kit({1: key(1)}, 1)
	save(upsave, 1)
	save(upsave, 2)
	check_hp(upsave.load_or_recover(path(), {}), 2, "the file itself")
	flip(path(), FileAccess.get_file_as_bytes(path()).size() - 1)
	var result := upsave.load_or_recover(path(), {})
	check_hp(result, 1, "the backup")
	check_eq(result.backup, 1, "backup")
	done()


func test_load_or_recover_does_not_roll_back_a_file_whose_key_is_missing() -> void:
	save(chain.kit(), 1)
	save(kit({2: key(2)}, 2), 2)
	for upsave: Upsave in [chain.kit(), kit({1: key(1)}, 1)]:
		var result := upsave.load_or_recover(path(), {})
		check_eq(result.error, Upsave.ERR_DECRYPT_FAILED, "error")
		check(result.data == null, "no data from the backup in clear")
	done()


func test_rewrite_encrypts_the_migrated_file() -> void:
	save_v1(kit({1: key(1)}, 1, 1))
	var upsave := kit({1: key(1), 2: key(2)}, 2)
	var options := {"allow_destructive": true, "rewrite": true}
	check_hp(upsave.load(path(), options), 30, "load")
	check_eq(upsave.read_meta(path()).version, 3, "version")
	check_eq(key_id_of(path()), 2, "key_id in the file")
	check_eq(key_id_of(path() + ".v1.bak"), 1, "the backup is the original")
	done()


func test_migrate_folder_migrates_encrypted_saves() -> void:
	save_v1(kit({1: key(1)}, 1, 1))
	var upsave := kit({1: key(1)}, 1)
	for dry_run in [true, false]:
		var options := {"allow_destructive": true, "dry_run": dry_run}
		var result := upsave.migrate_folder(dir, options)
		check_eq(result.report["migrated"].size(), 1, "migrated: %s" % result.report["text"])
		check_eq(upsave.read_meta(path()).version, 1 if dry_run else 3, "version")
	check_eq(key_id_of(path()), 1, "still encrypted")
	done()


func test_slots_work_on_encrypted_files() -> void:
	var slots := SaveSlots.new(dir.path_join("slots"), kit({1: key(1)}, 1))
	for hp in [1, 2]:
		var data := chain.player()
		data.hp = hp
		check_eq(slots.save("one", data, {"slot_name": "First"}).error, Upsave.OK, "save")
	check_eq(key_id_of(slots.path("one")), 1, "encrypted")
	check_eq(slots.list().size(), 1, "slots")
	check_eq(slots.list()[0]["meta"]["slot_name"], "First", "slot_name")
	check_hp(slots.load("one"), 2, "load")
	flip(slots.path("one"), FileAccess.get_file_as_bytes(slots.path("one")).size() - 1)
	check_hp(slots.load("one"), 1, "load from the backup")
	done()


func test_invalid_keys_are_errors() -> void:
	save(chain.kit())
	var before := FileAccess.get_file_as_bytes(path())
	var short := key(1).slice(1)
	for upsave: Upsave in [
		kit({1: key(1)}, 0), kit({1: short}, 1), kit({1: "text"}, 1), kit({256: key(1)}, 256),
	]:
		var result := upsave.save(path(), chain.player(), {})
		check_eq(result.error, Upsave.ERR_ENCODE, "save")
		check(result.message.contains("key"), "the message names the setting: %s" % result.message)
		check_eq(upsave.load(path(), {}).error, Upsave.ERR_DECODE, "load")
		check_eq(upsave.save_meta(path(), {}).error, Upsave.ERR_ENCODE, "save_meta")
	check_eq(FileAccess.get_file_as_bytes(path()), before, "file untouched")
	var inverted := kit({}, 1)
	inverted.keys = {key(1): 1}
	var message := inverted.save(path(), chain.player(), {}).message
	check(message.contains("keys: an id"), "the message names the setting: %s" % message)
	check(not message.contains(str(key(1)[0])), "the key is not printed: %s" % message)
	done()


func test_a_save_after_a_recovery_keeps_the_good_backup() -> void:
	for format in [Upsave.FORMAT_BINARY, Upsave.FORMAT_JSON]:
		var upsave := kit({1: key(1)}, 1)
		upsave.format = format
		upsave.backups = 1
		save(upsave, 1)
		save(upsave, 2)
		var bytes := FileAccess.get_file_as_bytes(path())
		var file := FileAccess.open(path(), FileAccess.WRITE)
		file.store_buffer(bytes.slice(0, bytes.size() - 3))
		file.close()
		check_hp(upsave.load_or_recover(path(), {}), 1, "recovered")
		save(upsave, 3)
		check_hp(upsave.load(path(), {}), 3, "the new save")
		check_hp(upsave.load(path() + ".bak1", {}), 1, "the good backup")
		save(upsave, 4)
		check_hp(upsave.load(path() + ".bak1", {}), 3, "rotated again")
	done()


func test_a_save_over_a_file_of_a_missing_key_keeps_it_apart() -> void:
	for other: Upsave in [kit({2: key(2)}, 2), chain.kit()]:
		var slots := SaveSlots.new(dir.path_join("slots"), kit({1: key(1)}, 1))
		slots.upsave.backups = 1
		var file := slots.path("one")
		for hp in [1, 2]:
			var data := chain.player()
			data.hp = hp
			slots.save("one", data)
		var old := FileAccess.get_file_as_bytes(file)
		other.backups = 1
		check_eq(other.save(file, chain.player(), {}).error, Upsave.OK, "save")
		check_hp(other.load(file, {}), 42, "the new save")
		check_eq(FileAccess.get_file_as_bytes(file + ".key1.bak"), old, "the file kept apart")
		check_hp(slots.upsave.load(file + ".bak1", {}), 1, "the good backup")
		check_eq(slots.list().size(), 1, "one slot")
		slots.delete("one")
		check_eq(DirAccess.get_files_at(slots.folder).size(), 0, "deleted with its slot")
	done()
