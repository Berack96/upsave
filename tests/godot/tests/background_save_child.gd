# Child SceneTree script used by `test_background_save.gd` to test frame delivery, drops, and quit.
extends SceneTree

const Chain := preload("res://tests/test_upsave.gd")


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 2:
		push_error("expected: <mode> <path>")
		quit(2)
		return
	var mode := args[0]
	var path := args[1]
	var chain := Chain.new()
	var kit: Upsave = chain.kit()

	if mode == "quit":
		for hp in [10, 20, 30, 40]:
			var data: PlayerData = chain.player()
			data.hp = hp
			kit.save_async(path, data, {"slot_name": "HP %d" % hp, "saved_at": 100 + hp})
		# Queue a failing save right before quitting: shutdown must log it.
		var bad := Upsave.new()
		bad.save_async(path + ".bad", chain.player(), {})
		quit(0)
		return

	if mode == "await":
		var data: PlayerData = chain.player()
		data.hp = 77
		var req: SaveRequest = kit.save_async(path, data, {"slot_name": "Frame"})
		if req.result != null:
			push_error("result was set before completion")
			quit(3)
			return
		var res: UpsaveResult = await req.wait()
		if res.error != Upsave.OK or req.result != res or kit.is_saving():
			push_error("first await failed: %s" % res.message)
			quit(3)
			return
		# Awaiting `wait()` on an already-completed request returns immediately.
		var again: UpsaveResult = await req.wait()
		if again != res:
			push_error("second await on completed request returned wrong result")
			quit(3)
			return
		# Snapshot error also delivers asynchronously on a frame so `await` never hangs.
		kit.backups = -1
		var err_req: SaveRequest = kit.save_async(path, data, {})
		var err_res: UpsaveResult = await err_req.wait()
		if err_res.error != Upsave.ERR_ENCODE or err_req.result != err_res or kit.is_saving():
			push_error("error await failed: %s" % err_res.error)
			quit(4)
			return
		# Overlapping awaits on the same slot: each request gets its own result, even if already done.
		kit.backups = 3
		var r1: SaveRequest = kit.save_async(path, data, {})
		kit.backups = -1
		var r2: SaveRequest = kit.save_async(path, data, {})
		var out1: UpsaveResult = await r1.wait()
		var out2: UpsaveResult = await r2.wait()
		if out1.error != Upsave.OK or out2.error != Upsave.ERR_ENCODE:
			push_error("overlapping awaits wrong: %d, %d" % [out1.error, out2.error])
			quit(5)
			return
		quit(0)
		return

	if mode == "unobserved_error":
		# Drop both kit and request without connecting `finished`: failure must be logged with push_error.
		var fire := func() -> void:
			var local := Upsave.new()
			local.save_async(path, chain.player(), {})
		fire.call()
		while kit.is_saving():
			await process_frame
		quit(0)
		return

	push_error("unknown mode: %s" % mode)
	quit(6)
