extends TestCase

const Chain := preload("res://tests/test_upsave.gd")
const SaveFiles := preload("res://addons/upsave/editor/save_files.gd")

var chain := Chain.new()


## A save of version 1 in the folder of the test.
func old_save() -> String:
	chain.dir = dir
	chain.save_v1()
	return chain.path()


func version_of(path: String) -> int:
	return chain.kit().read_meta(path).version


func test_inspect_shows_the_header_and_the_metadata() -> void:
	var result := SaveFiles.inspect(chain.kit(), old_save())
	check(not result["failed"], "inspected: %s" % result["text"])
	for line in ["format: binary", "schema version: 1", "slot name: Old"]:
		check(result["text"].contains(line), "shows %s" % line)
	done()


func test_verify_finds_a_corrupted_save_in_a_folder() -> void:
	var good := old_save()
	check(not SaveFiles.verify(chain.kit(), good)["failed"], "a good file")
	var bytes := FileAccess.get_file_as_bytes(good)
	bytes[bytes.size() - 1] ^= 0xff
	var bad := dir.path_join("bad.sav")
	FileAccess.open(bad, FileAccess.WRITE).store_buffer(bytes)
	var result := SaveFiles.verify(chain.kit(), dir)
	check(result["failed"], "the folder has a corrupted file")
	check(result["text"].contains("slot1.sav: ok"), "the good one is ok: %s" % result["text"])
	check(result["text"].contains("bad.sav: "), "the bad one is listed")
	done()


func test_migrate_dry_run_writes_nothing() -> void:
	var path := old_save()
	var blocked := SaveFiles.migrate(chain.kit(), dir, true, false)
	check(blocked["failed"], "a destructive migration needs the flag")
	var result := SaveFiles.migrate(chain.kit(), dir, true, true)
	check(not result["failed"], "dry run: %s" % result["text"])
	check(result["text"].contains("version 1 -> 3"), "would migrate: %s" % result["text"])
	check_eq(version_of(path), 1, "still version 1")
	done()


func test_migrate_rewrites_the_saves() -> void:
	var path := old_save()
	var result := SaveFiles.migrate(chain.kit(), dir, false, true)
	check(not result["failed"], "migrated: %s" % result["text"])
	check_eq(version_of(path), 3, "now version 3")
	check(FileAccess.file_exists(path + ".v1.bak"), "with the backup of version 1")
	done()
