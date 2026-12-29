# Child MainLoop (no SceneTree) script used by `test_background_save.gd`.
extends MainLoop

const Chain := preload("res://tests/test_upsave.gd")

var _ticks := 0
var _ok_events: Array[int] = []
var _err_events: Array[int] = []
var _ok_req: SaveRequest
var _err_req: SaveRequest
var _path := ""
var _failed := false


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		push_error("expected: <path>")
		_failed = true
		return
	_path = args[0]
	var chain := Chain.new()
	var kit: Upsave = chain.kit()
	var data: PlayerData = chain.player()
	data.hp = 66

	_ok_req = kit.save_async(_path, data, {"slot_name": "NoTree"})
	_ok_req.finished.connect(func(r: UpsaveResult) -> void: _ok_events.append(r.error))
	if _ok_events.size() != 0:
		push_error("finished emitted before save_async returned")
		_failed = true
	if not FileAccess.file_exists(_path):
		push_error("sync fallback did not write file immediately")
		_failed = true

	var bare := Upsave.new()
	_err_req = bare.save_async(_path + ".bad", data, {})
	_err_req.finished.connect(func(r: UpsaveResult) -> void: _err_events.append(r.error))
	if _err_events.size() != 0:
		push_error("error finished emitted before save_async returned")
		_failed = true


func _process(_delta: float) -> bool:
	_ticks += 1
	if _ticks < 2:
		return false
	if _ok_events != ([Upsave.OK] as Array[int]) or _ok_req.result == null or _ok_req.result.error != Upsave.OK:
		push_error("expected ok deferred signal, got %s" % [_ok_events])
		_failed = true
	if _err_events != ([Upsave.ERR_MISSING_MIGRATION] as Array[int]) or _err_req.result == null or _err_req.result.error != Upsave.ERR_MISSING_MIGRATION:
		push_error("expected err deferred signal, got %s" % [_err_events])
		_failed = true
	if _failed:
		print("NO_TREE_FAIL")
	else:
		print("NO_TREE_OK")
	return true
