# Runs every `test_*` method of the test scripts and exits with 1 if one fails.
extends SceneTree

const SAVES := "res://.saves"


func _init() -> void:
	var total := 0
	var failed := 0
	for file in DirAccess.get_files_at("res://tests"):
		if not file.begins_with("test_") or not file.ends_with(".gd"):
			continue
		var script: GDScript = load("res://tests/" + file)
		if script == null:
			failed += 1
			print("FAIL %s: the script does not load" % file)
			continue
		for method in script.get_script_method_list():
			var test: String = method["name"]
			if not test.begins_with("test_"):
				continue
			total += 1
			_clean(SAVES)
			var case: TestCase = script.new()
			case.dir = SAVES
			case.call(test)
			if not case.completed:
				case.failures.append("stopped before the end")
			if case.failures.is_empty():
				print("ok   %s %s" % [file, test])
			else:
				failed += 1
				print("FAIL %s %s" % [file, test])
				for failure in case.failures:
					print("     ", failure)
	print("%d passed, %d failed" % [total - failed, failed])
	quit(1 if failed > 0 or total == 0 else 0)


func _clean(path: String) -> void:
	DirAccess.make_dir_recursive_absolute(path)
	for folder in DirAccess.get_directories_at(path):
		_clean(path.path_join(folder))
		DirAccess.remove_absolute(path.path_join(folder))
	for file in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(file))
