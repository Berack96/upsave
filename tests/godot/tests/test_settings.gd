extends TestCase


func file() -> String:
	return dir.path_join("settings.json")


func write(text: String) -> void:
	var f := FileAccess.open(file(), FileAccess.WRITE)
	f.store_string(text)
	f.close()


func changed() -> GameSettings:
	var settings := GameSettings.new()
	settings.volume = 0.25
	settings.fullscreen = true
	settings.difficulty = 3
	settings.language = "it"
	settings.resolution = Vector2i(1920, 1080)
	settings.recent = ["a", "b"] as Array[String]
	settings.keys = {"jump": 32} as Dictionary[String, int]
	settings.codes = {32: &"jump"} as Dictionary[int, StringName]
	settings.actions = {&"jump": 32} as Dictionary[StringName, int]
	return settings


func check_changed(settings: GameSettings, what: String) -> void:
	check_eq(settings.volume, 0.25, what + " volume")
	check_eq(settings.fullscreen, true, what + " fullscreen")
	check_eq(settings.difficulty, 3, what + " difficulty")
	check_eq(typeof(settings.difficulty), TYPE_INT, what + " difficulty stays an int")
	check_eq(settings.language, "it", what + " language")
	check_eq(settings.resolution, Vector2i(1920, 1080), what + " resolution")
	check_eq(settings.recent, ["a", "b"] as Array[String], what + " recent")
	check_eq(settings.keys, {"jump": 32}, what + " keys")
	check_eq(settings.codes, {32: &"jump"}, what + " int keys")
	check_eq(settings.actions, {&"jump": 32}, what + " StringName keys")


func check_defaults(settings: Object, what: String) -> void:
	check(settings is GameSettings, what + ": a GameSettings")
	if settings is GameSettings:
		check_eq(settings.volume, 0.8, what + " volume")
		check_eq(settings.difficulty, 1, what + " difficulty")
		check_eq(settings.recent, [] as Array[String], what + " recent")


func test_a_missing_file_gives_the_defaults() -> void:
	check_defaults(Settings.load(file(), GameSettings), "missing file")
	done()


func test_settings_round_trip() -> void:
	check_eq(Settings.save(file(), changed()), OK, "save")
	var loaded := Settings.load(file(), GameSettings) as GameSettings
	check(loaded != null, "loaded")
	if loaded != null:
		check_changed(loaded, "loaded")
		check_eq(loaded.recent.get_typed_builtin(), TYPE_STRING, "recent stays typed")
	check(not FileAccess.file_exists(file() + ".tmp"), "no temporary file left")
	done()


func test_the_file_is_readable_json() -> void:
	Settings.save(file(), changed())
	var json = JSON.parse_string(FileAccess.get_file_as_string(file()))
	check(json is Dictionary, "a JSON object")
	if json is Dictionary:
		check_eq(json.get("language"), "it", "language in clear")
		check_eq(json.get("fullscreen"), true, "fullscreen in clear")
	done()


func test_a_wrong_type_falls_back_to_the_default() -> void:
	Settings.save(file(), changed())
	var json: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(file()))
	json["volume"] = "loud"
	json["recent"] = [1, 2]
	json["difficulty"] = 2.5
	json["unknown"] = 7
	json.erase("language")
	write(JSON.stringify(json))

	var settings := Settings.load(file(), GameSettings) as GameSettings
	check(settings != null, "loaded")
	if settings != null:
		check_eq(settings.volume, 0.8, "volume of the wrong type: default")
		check_eq(settings.recent, [] as Array[String], "list of the wrong items: default")
		check_eq(settings.difficulty, 1, "a fraction for an int: default")
		check_eq(settings.language, "en", "missing: default")
		check_eq(settings.fullscreen, true, "the others are kept")
		check_eq(settings.resolution, Vector2i(1920, 1080), "the others are kept")
	done()


func test_a_malformed_file_gives_the_defaults() -> void:
	for text in ["", "{", "[1, 2]", "not json"]:
		write(text)
		check_defaults(Settings.load(file(), GameSettings), "file %s" % text)
	done()
