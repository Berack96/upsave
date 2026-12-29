extends TestCase

const Chain := preload("res://tests/test_upsave.gd")

var chain := Chain.new()


## A kit for each format, compression, and with or without encryption.
func kits(latest: int = 3) -> Array[Upsave]:
	var list: Array[Upsave] = []
	for format in [Upsave.FORMAT_BINARY, Upsave.FORMAT_JSON]:
		for compression in [Upsave.COMPRESSION_NONE, Upsave.COMPRESSION_FAST, Upsave.COMPRESSION_SMALL]:
			for keys: Dictionary in [{}, {0: PackedByteArray(range(32))}]:
				var upsave := chain.kit(latest)
				upsave.format = format
				upsave.compression = compression
				upsave.keys = keys
				list.append(upsave)
	return list


func describe(upsave: Upsave) -> String:
	return "format %d, compression %d, %d keys" % [upsave.format, upsave.compression, upsave.keys.size()]


func path() -> String:
	return dir.path_join("slot1.sav")


## The names and the content of the files in the folder.
func files() -> Dictionary:
	var result := {}
	for file in DirAccess.get_files_at(dir):
		result[file] = FileAccess.get_file_as_bytes(dir.path_join(file))
	return result


func clean() -> void:
	for file in DirAccess.get_files_at(dir):
		DirAccess.remove_absolute(dir.path_join(file))


## The smallest `max_payload` that loads the file; leaves it set.
func smallest_limit(upsave: Upsave) -> int:
	var rejected := 0
	var accepted := 1000000
	while accepted - rejected > 1:
		upsave.max_payload = (accepted + rejected) / 2
		if upsave.load(path(), {"allow_destructive": true}).error == Upsave.OK:
			accepted = upsave.max_payload
		else:
			rejected = upsave.max_payload
	upsave.max_payload = accepted
	return accepted


func test_save_accepts_exactly_what_loads() -> void:
	for upsave in kits():
		clean()
		var meta := {"slot_name": "Game 1", "saved_at": 1000}
		check_eq(upsave.save(path(), chain.player(), meta).error, Upsave.OK, "first save")
		var limit := smallest_limit(upsave)
		var what := "%s, limit %d" % [describe(upsave), limit]
		check_eq(upsave.save(path(), chain.player(), meta).error, Upsave.OK, "at the limit: " + what)
		check_eq(upsave.load(path(), {}).error, Upsave.OK, "loads back: " + what)

		upsave.max_payload = limit - 1
		var before := files()
		check_eq(before.size(), 2, "the file and its backup")
		var result := upsave.save(path(), chain.player(), meta)
		check_eq(result.error, Upsave.ERR_PAYLOAD_TOO_LARGE, "over the limit: " + what)
		check(str(limit - 1) in result.message, "the message has the limit: %s" % result.message)
		check_eq(files(), before, "file and backup untouched: " + what)
	done()


func test_save_meta_never_makes_a_file_that_does_not_load() -> void:
	var refused := 0
	for upsave in kits():
		clean()
		upsave.save(path(), chain.player(), {})
		smallest_limit(upsave)
		var before := files()
		var result := upsave.save_meta(path(), {"slot_name": "x".repeat(5000)})
		if result.error != Upsave.OK:
			refused += 1
			check_eq(result.error, Upsave.ERR_PAYLOAD_TOO_LARGE, "save_meta: " + describe(upsave))
			check_eq(files(), before, "file untouched: " + describe(upsave))
		check_eq(upsave.load(path(), {}).error, Upsave.OK, "still loads: " + describe(upsave))
	# Only a JSON file in clear counts the metadata in its size.
	check_eq(refused, 3, "files that cannot take the new metadata")
	done()


func test_a_migrated_file_over_the_limit_is_not_written() -> void:
	for upsave in kits():
		clean()
		var v1 := chain.kit(1)
		v1.format = upsave.format
		v1.compression = upsave.compression
		v1.keys = upsave.keys
		var old := OldPlayer.new()
		old.name = "Ada"
		v1.save(path(), old, {})
		# Loads version 1, but version 3 has more fields.
		smallest_limit(upsave)
		clean_backup()
		var before := files()
		var result := upsave.load(path(), {"allow_destructive": true, "rewrite": true})
		check_eq(result.error, Upsave.ERR_PAYLOAD_TOO_LARGE, "rewrite: " + describe(upsave))
		for dry_run in [true, false]:
			var options := {"allow_destructive": true, "dry_run": dry_run}
			var report := upsave.migrate_folder(dir, options).report
			check_eq(report["failed"].size(), 1, "migrate_folder: " + describe(upsave))
		check_eq(files(), before, "nothing written: " + describe(upsave))
	done()


func test_read_meta_and_verify_use_max_payload() -> void:
	var upsave := chain.kit()
	upsave.format = Upsave.FORMAT_JSON
	upsave.save(path(), chain.player(), {})
	var size := smallest_limit(upsave)
	check_eq(upsave.verify(path()).error, Upsave.OK, "verify")
	check_eq(upsave.read_meta(path()).error, Upsave.OK, "read_meta")
	upsave.max_payload = size / 10
	check_eq(upsave.read_meta(path()).error, Upsave.ERR_PAYLOAD_TOO_LARGE, "read_meta over the limit")
	check_eq(upsave.verify(path()).error, Upsave.ERR_PAYLOAD_TOO_LARGE, "verify over the limit")
	done()


func clean_backup() -> void:
	DirAccess.remove_absolute(path() + ".v1.bak")
