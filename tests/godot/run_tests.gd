# Runs every `test_*` method of the test scripts and exits with 1 if one fails.
extends SceneTree

const SAVES := "res://.saves"


func _initialize() -> void:
	# Deferred: nodes added to the root enter the tree only once the main loop runs.
	_run.call_deferred()


func _run() -> void:
	var passed := 0
	var failed := 0
	for file in DirAccess.get_files_at("res://tests"):
		if not file.begins_with("test_") or not file.ends_with(".gd"):
			continue
		var script: GDScript = load("res://tests/" + file)
		if script == null or not script.can_instantiate():
			failed += 1
			print("FAIL %s: the script does not load" % file)
			continue
		for method in script.get_script_method_list():
			var test: String = method["name"]
			if not test.begins_with("test_"):
				continue
			_clean(SAVES)
			var case: TestCase = script.new()
			case.dir = SAVES
			case.call(test)
			if not case.completed:
				case.failures.append("stopped before the end")
			if case.failures.is_empty():
				passed += 1
				print("ok   %s %s" % [file, test])
			else:
				failed += 1
				print("FAIL %s %s" % [file, test])
				for failure in case.failures:
					print("     ", failure)
	print("%d passed, %d failed" % [passed, failed])
	quit(1 if failed > 0 or passed == 0 else 0)


func _clean(path: String) -> void:
	DirAccess.make_dir_recursive_absolute(path)
	for folder in DirAccess.get_directories_at(path):
		_clean(path.path_join(folder))
		DirAccess.remove_absolute(path.path_join(folder))
	for file in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(file))
