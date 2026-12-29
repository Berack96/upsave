extends TestCase

const Chain := preload("res://tests/test_upsave.gd")


func slots() -> SaveSlots:
	return SaveSlots.new(dir.path_join("slots"), Chain.new().kit())


func player(hp: int) -> PlayerData:
	var data: PlayerData = Chain.new().player()
	data.hp = hp
	return data


func test_path_of_a_slot() -> void:
	check_eq(slots().path("one"), dir.path_join("slots/one.sav"), "path")
	var custom := slots()
	custom.extension = "save"
	check_eq(custom.path("one"), dir.path_join("slots/one.save"), "custom extension")
	done()


func test_a_missing_folder_has_no_slots() -> void:
	check_eq(slots().list(), [] as Array[Dictionary], "list")
	done()


func test_save_creates_the_folder_and_load_reads_it_back() -> void:
	var s := slots()
	check_eq(s.save("one", player(5), {"slot_name": "First"}).error, Upsave.OK, "save")
	check(FileAccess.file_exists(s.path("one")), "file")
	var result := s.load("one")
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	if result.data != null:
		check_eq(result.data.hp, 5, "hp")
	done()


func test_list_sorts_by_save_time_and_skips_backups() -> void:
	var s := slots()
	s.save("old", player(1), {"slot_name": "Old", "saved_at": 100})
	s.save("new", player(2), {"slot_name": "New", "saved_at": 200})
	s.save("new", player(3), {"slot_name": "Newer", "saved_at": 300})
	var file := FileAccess.open(s.path("broken"), FileAccess.WRITE)
	file.store_string("not a save")
	file.close()

	var list := s.list()
	check_eq(list.size(), 3, "slots, without the backups")
	if list.size() == 3:
		check_eq(list[0]["slot"], "new", "most recent first")
		check_eq(list[0]["meta"]["slot_name"], "Newer", "its metadata")
		check_eq(list[0]["path"], s.path("new"), "its path")
		check_eq(list[0]["version"], 3, "its version")
		check_eq(list[0]["error"], Upsave.OK, "no error")
		check_eq(list[1]["slot"], "old", "then the older one")
		check_eq(list[2]["slot"], "broken", "damaged last")
		check_eq(list[2]["error"], Upsave.ERR_WRONG_MAGIC, "its error")
		check(list[2]["message"] != "", "its message")
	done()


func test_list_needs_no_migrations() -> void:
	var s := slots()
	s.save("one", player(1), {"slot_name": "First"})
	var bare := SaveSlots.new(s.folder, Upsave.new())
	check_eq(bare.list().size(), 1, "listed")
	check_eq(bare.list()[0]["meta"]["slot_name"], "First", "slot_name")
	done()


func test_load_recovers_from_a_backup() -> void:
	var s := slots()
	s.save("one", player(1), {})
	s.save("one", player(2), {})
	var bytes := FileAccess.get_file_as_bytes(s.path("one"))
	bytes[bytes.size() - 1] ^= 1
	var file := FileAccess.open(s.path("one"), FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()
	var result := s.load("one")
	check_eq(result.error, Upsave.OK, "load: %s" % result.message)
	check_eq(result.backup, 1, "backup")
	done()


func test_delete_removes_the_slot_and_its_backups() -> void:
	var s := slots()
	s.save("one", player(1), {})
	s.save("one", player(2), {})
	s.save("one.extra", player(3), {})
	s.save("one.sav", player(4), {})
	s.delete("one")
	var left := Array(DirAccess.get_files_at(s.folder))
	left.sort()
	check_eq(left, ["one.extra.sav", "one.sav.sav"], "only the other slots are left")
	s.delete("one.sav")
	check_eq(Array(DirAccess.get_files_at(s.folder)), ["one.extra.sav"], "a slot named like a file")
	done()


func test_delete_removes_backup_staging_files() -> void:
	var s := slots()
	s.save("one", player(1), {})
	for suffix in [".tmp", ".bak1.tmp", ".bak2.tmp", ".key1.bak.tmp", ".large.bak.tmp"]:
		var f := FileAccess.open(s.path("one") + suffix, FileAccess.WRITE)
		f.store_string("staging")
		f.close()
	s.delete("one")
	check_eq(Array(DirAccess.get_files_at(s.folder)), [], "all staging files removed")
	done()
