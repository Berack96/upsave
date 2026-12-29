extends TestCase

const Chain := preload("res://tests/test_upsave.gd")

const KEY_1 := "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"


func kit() -> Upsave:
	return Chain.new().kit()


func player(hp: int = 100) -> PlayerData:
	var data: PlayerData = Chain.new().player()
	data.hp = hp
	return data


func test_save_async_matches_sync_bytes_and_snapshots_immediately() -> void:
	var u := kit()
	var d := player(42)
	var meta := {
		"slot_name": "Snap",
		"saved_at": 1000,
		"play_time_secs": 12,
		"screenshot": PackedByteArray([1, 2, 3, 4]),
	}
	var sync_path := dir.path_join("sync.sav")
	var async_path := dir.path_join("async.sav")
	check_eq(u.save(sync_path, d, meta).error, Upsave.OK, "sync save")

	var events: Array[UpsaveResult] = []
	var req := u.save_async(async_path, d, meta)
	check(req.result == null, "result is null until delivery")
	req.finished.connect(func(r: UpsaveResult) -> void: events.append(r))
	check(u.is_saving(), "is_saving right after save_async")
	# Mutate data and meta immediately: the background write must use the main-thread snapshot.
	d.hp = 999
	d.name = "Mutated"
	meta["slot_name"] = "Mutated"
	u.flush()

	check(not u.is_saving(), "not saving after flush")
	check_eq(events.size(), 1, "one signal")
	if events.size() == 1:
		check_eq(events[0].error, Upsave.OK, "signal ok: %s" % events[0].message)
		check_eq(events[0].version, 3, "signal version")
		check_eq(req.result, events[0], "stored result matches signal")
	check_eq(
		FileAccess.get_file_as_bytes(async_path),
		FileAccess.get_file_as_bytes(sync_path),
		"binary bytes match sync",
	)
	var loaded := u.load(async_path, {})
	check_eq(loaded.error, Upsave.OK, "load")
	if loaded.data != null:
		check_eq(loaded.data.hp, 42, "snapshot hp kept")
		check_eq(loaded.data.name, "Ada", "snapshot name kept")
	check_eq(loaded.meta["slot_name"], "Snap", "snapshot meta kept")
	done()


func test_save_async_json_and_encrypted() -> void:
	var u := kit()
	u.format = Upsave.FORMAT_JSON
	u.compression = Upsave.COMPRESSION_NONE
	var d := player(55)
	var meta := {"slot_name": "Json", "saved_at": 2000}
	var sync_path := dir.path_join("sync.json.sav")
	var async_path := dir.path_join("async.json.sav")
	check_eq(u.save(sync_path, d, meta).error, Upsave.OK, "sync json")
	var jreq := u.save_async(async_path, d, meta)
	u.flush()
	check(jreq.result != null and jreq.result.error == Upsave.OK, "json async ok")
	check_eq(
		FileAccess.get_file_as_bytes(async_path),
		FileAccess.get_file_as_bytes(sync_path),
		"json bytes match sync",
	)

	u.format = Upsave.FORMAT_BINARY
	u.compression = Upsave.COMPRESSION_FAST
	u.keys = {1: KEY_1.hex_decode()}
	u.key_id = 1
	var enc_path := dir.path_join("enc.sav")
	var events: Array[UpsaveResult] = []
	var ereq := u.save_async(enc_path, d, meta)
	ereq.finished.connect(func(r: UpsaveResult) -> void: events.append(r))
	u.flush()
	check_eq(events.size(), 1, "encrypted signal")
	if events.size() == 1:
		check_eq(events[0].error, Upsave.OK, "encrypted ok: %s" % events[0].message)
	var loaded := u.load(enc_path, {})
	check_eq(loaded.error, Upsave.OK, "encrypted load")
	if loaded.data != null:
		check_eq(loaded.data.hp, 55, "encrypted hp")
	done()


func test_consecutive_saves_keep_order_and_each_gets_own_result() -> void:
	var u := kit()
	var path := dir.path_join("slot.sav")
	var order: Array[int] = []
	var reqs: Array[SaveRequest] = []
	for hp in [1, 2, 3, 4]:
		var req := u.save_async(path, player(hp), {"saved_at": 100 + hp})
		req.finished.connect(func(_r: UpsaveResult) -> void: order.append(hp))
		reqs.append(req)
	# Overlapping failing save on the same slot gets its own error result without affecting earlier ones.
	u.backups = -1
	var bad_req := u.save_async(path, player(5), {})
	var bad_err := [-1]
	bad_req.finished.connect(func(r: UpsaveResult) -> void: bad_err[0] = r.error)
	u.flush()

	check_eq(order, [1, 2, 3, 4] as Array[int], "FIFO delivery order")
	for req in reqs:
		check(req.result != null and req.result.error == Upsave.OK, "each good req ok")
	check_eq(bad_err[0], Upsave.ERR_ENCODE, "failing req got ERR_ENCODE")
	check(bad_req.result != null and bad_req.result.error == Upsave.ERR_ENCODE, "stored bad result")

	u.backups = 3
	var loaded := u.load(path, {})
	check_eq(loaded.error, Upsave.OK, "load newest")
	if loaded.data != null:
		check_eq(loaded.data.hp, 4, "newest hp wins")
	for i in range(1, 4):
		var bak := u.load("%s.bak%d" % [path, i], {})
		check_eq(bak.error, Upsave.OK, "bak%d valid" % i)
		if bak.data != null:
			check_eq(bak.data.hp, 4 - i, "bak%d hp" % i)
	done()


func test_errors_are_delivered_asynchronously_per_request() -> void:
	var u := kit()
	var results: Array[int] = []

	# 1. Payload limit exceeded on binary snapshot.
	u.max_payload = 8
	var r1 := u.save_async(dir.path_join("too_big.sav"), player(1), {})
	check(r1.result == null, "r1 not emitted before return")
	r1.finished.connect(func(r: UpsaveResult) -> void: results.append(r.error))

	# 2. Payload limit exceeded on worker-side JSON encode.
	u.format = Upsave.FORMAT_JSON
	var r2 := u.save_async(dir.path_join("too_big_json.sav"), player(2), {})
	r2.finished.connect(func(r: UpsaveResult) -> void: results.append(r.error))

	# 3. Missing migrations on snapshot.
	var bare := Upsave.new()
	var r3 := bare.save_async(dir.path_join("no_mig.sav"), player(3), {})
	check(r3.result == null, "r3 not emitted before return")
	r3.finished.connect(func(r: UpsaveResult) -> void: results.append(r.error))

	# 4. Worker-side I/O error (target path is an existing directory).
	u.format = Upsave.FORMAT_BINARY
	u.max_payload = 64 * 1024 * 1024
	var bad_dir := dir.path_join("is_a_dir")
	DirAccess.make_dir_recursive_absolute(bad_dir)
	var r4 := u.save_async(bad_dir, player(4), {})
	r4.finished.connect(func(r: UpsaveResult) -> void: results.append(r.error))

	# Global flush delivers all pending requests across instances.
	u.flush()
	check_eq(
		results,
		[Upsave.ERR_PAYLOAD_TOO_LARGE, Upsave.ERR_PAYLOAD_TOO_LARGE, Upsave.ERR_MISSING_MIGRATION, Upsave.ERR_IO] as Array[int],
		"all four errors delivered in order",
	)
	check(r1.result.message != "", "binary message")
	check(r4.result.message != "", "io message")
	done()


func test_dropping_local_kit_and_request_still_delivers_signal() -> void:
	var path := dir.path_join("dropped.sav")
	var events: Array[int] = []
	var weak_kit: Array[WeakRef] = []
	var start := func() -> void:
		var local := kit()
		weak_kit.append(weakref(local))
		var req := local.save_async(path, player(13), {})
		req.finished.connect(func(r: UpsaveResult) -> void: events.append(r.error))
	start.call()
	# Local kit was dropped, yet global is_saving is true and another instance's flush delivers.
	var other := kit()
	check(weak_kit[0].get_ref() == null, "local kit dropped")
	check(other.is_saving(), "global is_saving sees dropped kit's save")
	other.flush()
	check(not other.is_saving(), "idle after flush")
	check_eq(events, [Upsave.OK] as Array[int], "dropped kit's request still emitted finished")
	check_eq(other.load(path, {}).data.hp, 13, "dropped kit's save reached disk")
	done()


func test_operations_and_path_aliases_wait_for_pending_saves() -> void:
	var u := kit()
	var path := dir.path_join("pending.sav")

	# Path alias with `..` must still wait for all pending saves.
	for _i in 10:
		u.save_async(path, player(50), {})
	u.save_async(path, player(99), {"slot_name": "Alias", "saved_at": 999})
	var abs_path := ProjectSettings.globalize_path(path)
	var alias_path := abs_path.get_base_dir().path_join("..").path_join(abs_path.get_base_dir().get_file()).path_join("pending.sav")
	var other := kit()
	var alias_loaded := other.load(alias_path, {})
	check_eq(alias_loaded.error, Upsave.OK, "alias load ok")
	if alias_loaded.data != null:
		check_eq(alias_loaded.data.hp, 99, "alias load saw newest hp")

	# read_meta and verify wait for pending save.
	u.save_async(path, player(22), {"slot_name": "TwentyTwo", "saved_at": 222})
	var meta := u.read_meta(path)
	check_eq(meta.error, Upsave.OK, "read_meta waited")
	check_eq(meta.meta["slot_name"], "TwentyTwo", "read_meta saw new meta")
	check_eq(u.verify(path).error, Upsave.OK, "verify waited")

	# save_meta waits for pending save.
	u.save_async(path, player(33), {"slot_name": "OldMeta", "saved_at": 333})
	check_eq(u.save_meta(path, {"slot_name": "Patched", "saved_at": 334}).error, Upsave.OK, "save_meta waited")
	check_eq(u.read_meta(path).meta["slot_name"], "Patched", "patched meta kept")

	# synchronous save waits for pending async save and wins.
	u.save_async(path, player(44), {"saved_at": 444})
	check_eq(u.save(path, player(45), {"saved_at": 445}).error, Upsave.OK, "sync save waited")
	check_eq(u.load(path, {}).data.hp, 45, "sync save won")

	# SaveSlots.save_async returns SaveRequest; list and delete wait for pending saves.
	var slots := SaveSlots.new(dir.path_join("slots"), u)
	var sreq: SaveRequest = slots.save_async("hero", player(50), {"slot_name": "Hero", "saved_at": 500})
	var listed := slots.list()
	check_eq(listed.size(), 1, "list sees pending slot")
	check(sreq.result != null and sreq.result.error == Upsave.OK, "SaveSlots request delivered")
	slots.save_async("hero", player(51), {"slot_name": "Hero2", "saved_at": 501})
	slots.delete("hero")
	u.flush()
	check(not FileAccess.file_exists(slots.path("hero")), "deleted slot was not resurrected")

	# migrate_folder waits for pending save in the folder.
	var folder := dir.path_join("mig")
	DirAccess.make_dir_recursive_absolute(folder)
	var v1 := Chain.new().kit(1)
	var old_data := OldPlayer.new()
	old_data.name = "Old"
	old_data.hp = 9
	old_data.legacy_score = 1
	v1.save_async(folder.path_join("a.sav"), old_data, {})
	var report := u.migrate_folder(folder, {"allow_destructive": true})
	check_eq(report.error, Upsave.OK, "migrate_folder waited")
	check_eq(report.report["migrated"].size(), 1, "migrated pending v1 save")
	u.flush()
	done()


func test_reentrant_finished_handler() -> void:
	var u := kit()
	var p1 := dir.path_join("first.sav")
	var p2 := dir.path_join("second.sav")
	var seen: Array[String] = []
	var saw_not_saving := [false]
	var r1 := u.save_async(p1, player(7), {})
	r1.finished.connect(func(r: UpsaveResult) -> void:
		seen.append(p1)
		check_eq(r.error, Upsave.OK, "first ok")
		saw_not_saving[0] = not u.is_saving()
		check_eq(u.load(p1, {}).data.hp, 7, "load inside handler")
		var r2 := u.save_async(p2, player(8), {})
		r2.finished.connect(func(r2_res: UpsaveResult) -> void:
			seen.append(p2)
			check_eq(r2_res.error, Upsave.OK, "second ok")))
	u.flush()
	u.flush()
	check(saw_not_saving[0], "is_saving false when last signal fires")
	check_eq(seen, [p1, p2] as Array[String], "both signals fired in order")
	check_eq(u.load(p2, {}).data.hp, 8, "second save written")
	done()


func test_saving_inside_migration_callback_is_refused() -> void:
	var target := dir.path_join("mig_reentrant.sav")
	var v1 := Chain.new().kit(1)
	var old := OldPlayer.new()
	old.name = "Ada"
	old.hp = 10
	old.legacy_score = 1
	check_eq(v1.save(target, old, {}).error, Upsave.OK, "save v1")

	var mig_script := GDScript.new()
	mig_script.source_code = (
		"extends SaveMigration\n"
		+ "var kit: Upsave\n"
		+ "var target: String\n"
		+ "var payload: SaveData\n"
		+ "var sync_res: UpsaveResult\n"
		+ "var async_req: SaveRequest\n"
		+ "func migrate(old: Dictionary) -> Dictionary:\n"
		+ "\tsync_res = kit.save(target, payload, {})\n"
		+ "\tasync_req = kit.save_async(target, payload, {})\n"
		+ "\told[\"inventory\"] = []\n"
		+ "\treturn old\n"
	)
	mig_script.reload()

	var base_chain := Chain.new().chain(3)
	var custom_m2: SaveMigration = mig_script.new()
	custom_m2.version = 2
	custom_m2.name = "reentrant"
	custom_m2.schema = base_chain.migrations[1].schema
	var v3 := Upsave.new()
	v3.migrations = SaveMigrations.new()
	v3.migrations.migrations = [base_chain.migrations[0], custom_m2, base_chain.migrations[2]] as Array[SaveMigration]
	custom_m2.kit = v3
	custom_m2.target = target
	custom_m2.payload = player(99)

	var loaded := v3.load(target, {"allow_destructive": true, "rewrite": true})
	v3.flush()
	check_eq(loaded.error, Upsave.OK, "load succeeds: %s" % loaded.message)
	if loaded.data != null:
		check_eq(loaded.data.hp, 10, "migrated hp preserved")
	check(custom_m2.sync_res != null and custom_m2.sync_res.error == Upsave.ERR_ENCODE, "sync save refused")
	check(custom_m2.sync_res != null and "migration" in custom_m2.sync_res.message.to_lower(), "sync error names migration")
	check(custom_m2.async_req != null and custom_m2.async_req.result != null, "async req finished")
	if custom_m2.async_req != null and custom_m2.async_req.result != null:
		check_eq(custom_m2.async_req.result.error, Upsave.ERR_ENCODE, "async save refused")
		check("migration" in custom_m2.async_req.result.message.to_lower(), "async error names migration")
	# Saving works again once migration finishes.
	check_eq(v3.save(target, player(77), {}).error, Upsave.OK, "save works after migration")
	# Break cycle before finishing.
	custom_m2.kit = null
	custom_m2.payload = null
	custom_m2.sync_res = null
	custom_m2.async_req = null
	done()


func test_request_wait_completed_and_readonly_surface() -> void:
	var u := kit()
	var req := u.save_async(dir.path_join("wait_done.sav"), player(31), {})
	check(not req.has_method("_poll"), "_poll is not exposed")
	check(not req.has_method("set_result"), "result has no setter")
	check(req.wait() is Signal, "wait returns Signal while pending")
	u.flush()
	var res: UpsaveResult = await req.wait()
	check(res != null and res == req.result, "await wait() on completed request continues at once")
	check_eq(res.error, Upsave.OK, "completed request ok")
	done()


func test_frame_delivery_unobserved_error_quit_and_no_scenetree() -> void:
	var project := ProjectSettings.globalize_path("res://")
	var godot := OS.get_executable_path()

	# 1. `await req.wait()` (pending and completed) + overlapping awaits delivered via SceneTree.process_frame.
	var await_path := ProjectSettings.globalize_path(dir.path_join("await.sav"))
	var out_await: Array = []
	var code_await := OS.execute(
		godot,
		["--headless", "--path", project, "-s", "res://tests/background_save_child.gd", "--", "await", await_path],
		out_await,
		true,
	)
	check_eq(code_await, 0, "await child exit: %s" % "\n".join(out_await))
	check(not "\n".join(out_await).contains("ObjectDB instances leaked"), "await child no leaks")
	var loaded_await := kit().load(await_path, {})
	check_eq(loaded_await.error, Upsave.OK, "await file loads")
	if loaded_await.data != null:
		check_eq(loaded_await.data.hp, 77, "await hp")

	# 2. Unobserved failing save logs via push_error (never silent).
	var unobs_path := ProjectSettings.globalize_path(dir.path_join("unobs.sav"))
	var out_unobs: Array = []
	var code_unobs := OS.execute(
		godot,
		["--headless", "--path", project, "-s", "res://tests/background_save_child.gd", "--", "unobserved_error", unobs_path],
		out_unobs,
		true,
	)
	var unobs_text := "\n".join(out_unobs)
	check_eq(code_unobs, 0, "unobserved child exit: %s" % unobs_text)
	check(unobs_text.contains("background save failed"), "unobserved error logged: %s" % unobs_text)
	check(not unobs_text.contains("ObjectDB instances leaked"), "unobserved child no leaks")

	# 3. Game quits immediately after queuing 4 valid saves and 1 failing save without flush().
	var quit_path := ProjectSettings.globalize_path(dir.path_join("quit.sav"))
	var out_quit: Array = []
	var code_quit := OS.execute(
		godot,
		["--headless", "--path", project, "-s", "res://tests/background_save_child.gd", "--", "quit", quit_path],
		out_quit,
		true,
	)
	var quit_text := "\n".join(out_quit)
	check_eq(code_quit, 0, "quit child exit: %s" % quit_text)
	check(quit_text.contains("background save failed"), "shutdown logged undelivered failure: %s" % quit_text)
	check(not quit_text.contains("ObjectDB instances leaked"), "quit child no leaks")
	var u := kit()
	var loaded_quit := u.load(quit_path, {})
	check_eq(loaded_quit.error, Upsave.OK, "quit file loads: %s" % loaded_quit.message)
	if loaded_quit.data != null:
		check_eq(loaded_quit.data.hp, 40, "newest queued save finished before exit")
	var bak1 := u.load(quit_path + ".bak1", {})
	check_eq(bak1.error, Upsave.OK, "quit bak1 valid")
	if bak1.data != null:
		check_eq(bak1.data.hp, 30, "quit bak1 hp")

	# 4. Running under a bare MainLoop (no SceneTree) saves synchronously and delivers via request.
	var notree_path := ProjectSettings.globalize_path(dir.path_join("notree.sav"))
	var out_notree: Array = []
	var code_notree := OS.execute(
		godot,
		["--headless", "--path", project, "-s", "res://tests/background_save_no_tree.gd", "--", notree_path],
		out_notree,
		true,
	)
	var notree_text := "\n".join(out_notree)
	check_eq(code_notree, 0, "no_tree child exit: %s" % notree_text)
	check(notree_text.contains("NO_TREE_OK"), "no_tree checks passed: %s" % notree_text)
	check(not notree_text.contains("ObjectDB instances leaked"), "no_tree child no leaks")
	var loaded_notree := u.load(notree_path, {})
	check_eq(loaded_notree.error, Upsave.OK, "no_tree file loads")
	if loaded_notree.data != null:
		check_eq(loaded_notree.data.hp, 66, "no_tree hp")
	done()
