## Schema of the `SaveData` classes, its diff from the latest snapshot and the generation of the
## migrations in `upsave/migrations/`. Used by the editor panel, the build hook and the headless check.
@tool
extends RefCounted

const DIR := "res://upsave/migrations"
const INDEX := "index.tres"
const SCALARS := {
	TYPE_BOOL: "bool",
	TYPE_INT: "i64",
	TYPE_FLOAT: "f64",
	TYPE_STRING: "string",
	TYPE_STRING_NAME: "string_name",
	TYPE_VECTOR2: "vector2",
	TYPE_VECTOR3: "vector3",
	TYPE_VECTOR4: "vector4",
	TYPE_COLOR: "color",
	TYPE_RECT2: "rect2",
	TYPE_QUATERNION: "quaternion",
}


## `{"schema": json}` of the `SaveData` class `root` and the classes it refers to, or `{"error"}`.
static func schema_of(root: Script) -> Dictionary:
	var types := {}
	var error := _add_class(root, types)
	if error != "":
		return {"error": error}
	return {"schema": JSON.stringify({"root": {"ref": root.get_global_name()}, "types": types}, "\t")}


## The migrations of `dir`, `null` if there are none.
static func load_index(dir: String) -> SaveMigrations:
	var path := dir.path_join(INDEX)
	if not FileAccess.file_exists(path):
		return null
	return ResourceLoader.load(path, "", ResourceLoader.CACHE_MODE_REPLACE) as SaveMigrations


## The global script class called `name`, or `null`.
static func class_script(name: String) -> Script:
	for found in ProjectSettings.get_global_class_list():
		if found["class"] == name:
			return load(found["path"])
	return null


## The state of `dir` against the class `root`, by default the root of the latest snapshot:
## `root`, `schema`, `version` (of the next migration), `diff` from the latest snapshot (empty
## without one), `renames` (possible renames of the root fields) and `error`.
static func state(dir: String, root: Script = null) -> Dictionary:
	var index := load_index(dir)
	var latest: SaveMigration = null
	if index != null and not index.migrations.is_empty():
		latest = index.migrations.back()
	var result := {"version": 1 if latest == null else latest.version + 1, "diff": {}, "renames": []}
	if index == null and FileAccess.file_exists(dir.path_join(INDEX)):
		result["error"] = "%s does not load as SaveMigrations" % dir.path_join(INDEX)
		return result
	if root == null and latest != null:
		var name: String = JSON.parse_string(latest.schema).get("root", {}).get("ref", "")
		root = class_script(name)
		if root == null:
			result["error"] = "no class named %s, the root of the latest snapshot" % name
			return result
	if root == null:
		result["error"] = "no migrations in %s: generate the first one in the upsave panel" % dir
		return result
	result["root"] = root
	var schema := schema_of(root)
	if schema.has("error"):
		result["error"] = schema["error"]
		return result
	result["schema"] = schema["schema"]
	if latest == null:
		return result
	var upsave := Upsave.new()
	upsave.migrations = index
	var diff := upsave.schema_diff(schema["schema"])
	if diff.error != Upsave.OK:
		result["error"] = diff.message
		return result
	result["diff"] = diff.diff
	var fields: Dictionary = diff.diff.get("types", {}).get(root.get_global_name(), {}).get("struct", {})
	result["renames"] = fields.get("renames", [])
	return result


## Empty if the data of `dir` matches its latest snapshot, otherwise why not.
static func check(dir: String) -> String:
	var current := state(dir)
	if current.has("error"):
		return current["error"]
	if not current["diff"].is_empty():
		return "the schema changed, generate a migration:\n" + describe(current["diff"])
	return ""


## Writes `NNNN_<name>/{schema.json, migration.gd}` for the current schema of `root` and adds it to
## `index.tres`. `renames` maps removed root fields to the added ones they became. Empty, or the error.
static func generate(dir: String, name: String, root: Script, renames: Dictionary) -> String:
	if not name.is_valid_ascii_identifier():
		return "the name must be letters, digits and _, not %s" % name
	var current := state(dir, root)
	if current.has("error"):
		return current["error"]
	var version: int = current["version"]
	var index := load_index(dir)
	if index != null and current["diff"].is_empty():
		return "the schema did not change"
	for target in renames.values():
		if renames.values().count(target) > 1:
			return "%s is the new name of more than one field" % target
	var folder := dir.path_join("%04d_%s" % [version, name])
	if DirAccess.dir_exists_absolute(folder):
		return "%s already exists" % folder
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		return "cannot create %s" % folder
	var error := _add(dir, folder, version, name, root, renames, current["schema"], index)
	# A half-written folder would block the next try.
	if error != "":
		for file in DirAccess.get_files_at(folder):
			DirAccess.remove_absolute(folder.path_join(file))
		DirAccess.remove_absolute(folder)
	return error


## Writes the files of the new migration in `folder` and adds it to `index`.
static func _add(dir: String, folder: String, version: int, name: String, root: Script, renames: Dictionary, schema: String, index: SaveMigrations) -> String:
	var error := _write(folder.path_join("schema.json"), schema)
	if error != "":
		return error
	var migration := SaveMigration.new()
	if index == null:
		index = SaveMigrations.new()
	else:
		var latest: SaveMigration = index.migrations.back()
		var old: Dictionary = JSON.parse_string(latest.schema)
		var diff := _diff_after_renames(latest.schema, schema, renames)
		var code := _migration(old, schema, root, renames, diff)
		error = _write(folder.path_join("migration.gd"), code)
		if error != "":
			return error
		var script := ResourceLoader.load(folder.path_join("migration.gd"), "", ResourceLoader.CACHE_MODE_REPLACE) as Script
		if script == null or not script.can_instantiate():
			return "the generated %s does not load" % folder.path_join("migration.gd")
		migration = script.new()
		migration.destructive = diff.get("destructive", false)
	migration.version = version
	migration.name = name
	migration.schema = schema
	var migrations := index.migrations.duplicate()
	migrations.append(migration)
	index.migrations = migrations
	if ResourceSaver.save(index, dir.path_join(INDEX)) != OK:
		return "cannot write %s" % dir.path_join(INDEX)
	return ""


## The diff as lines a person reads.
static func describe(diff: Dictionary) -> String:
	var lines: Array[String] = []
	if diff.get("root") != null:
		lines.append("root: %s -> %s" % [_type(diff["root"]["old"]), _type(diff["root"]["new"])])
	for name in diff.get("types_added", []):
		lines.append("+ type %s" % name)
	for name in diff.get("types_removed", []):
		lines.append("- type %s" % name)
	var types: Dictionary = diff.get("types", {})
	for name in types:
		lines.append("%s:" % name)
		if types[name].has("struct"):
			_describe_fields(types[name]["struct"], "  ", lines)
			continue
		var variants: Dictionary = types[name]["enum"]
		for variant in variants["added"]:
			lines.append("  + variant %s" % variant)
		for variant in variants["removed"]:
			lines.append("  - variant %s (loses data)" % variant)
		for variant in variants["changed"]:
			lines.append("  ~ variant %s:" % variant)
			_describe_fields(variants["changed"][variant], "    ", lines)
		if variants["reordered"]:
			lines.append("  variants reordered")
	if diff.get("destructive", false):
		lines.append("The migration loses data: it is applied only with allow_destructive.")
	return "\n".join(lines)


static func _describe_fields(fields: Dictionary, indent: String, lines: Array[String]) -> void:
	for field in fields["added"]:
		lines.append("%s+ %s: %s" % [indent, field["name"], _type(field["type"])])
	for field in fields["removed"]:
		lines.append("%s- %s: %s (loses data)" % [indent, field["name"], _type(field["type"])])
	for field in fields["changed"]:
		var change: Dictionary = fields["changed"][field]
		var loses := "" if change["compatible"] else " (loses data)"
		lines.append("%s~ %s: %s -> %s%s" % [indent, field, _type(change["old"]), _type(change["new"]), loses])
	for rename in fields["renames"]:
		lines.append("%s? %s may be renamed to %s" % [indent, rename[0], rename[1]])
	if fields["reordered"]:
		lines.append("%sfields reordered" % indent)


static func _type(type: Variant) -> String:
	return type if type is String else JSON.stringify(type)


## Adds the struct of `script` and of the classes it refers to; the error, if any.
static func _add_class(script: Script, types: Dictionary) -> String:
	var name := script.get_global_name()
	if name == "" or not ClassDB.is_parent_class(script.get_instance_base_type(), "SaveData"):
		return "%s is not a SaveData class with a class_name" % script.resource_path
	if types.has(name):
		return ""
	types[name] = {}
	var data: Object = script.new()
	var fields := []
	var wanted := PROPERTY_USAGE_SCRIPT_VARIABLE | PROPERTY_USAGE_STORAGE
	for property in data.get_property_list():
		if property["usage"] & wanted != wanted:
			continue
		var at: String = "%s.%s" % [name, property["name"]]
		var value: Variant = data.get(property["name"])
		var type: Variant
		match property["type"]:
			TYPE_OBJECT:
				type = _ref(class_script(property["class_name"]), at, types)
				if not _is_error(type):
					type = {"option": type}
			TYPE_ARRAY:
				type = _element(value.get_typed_builtin(), value.get_typed_script(), at, types)
				if not _is_error(type):
					type = {"list": type}
			TYPE_DICTIONARY:
				var key: Variant = _element(value.get_typed_key_builtin(), value.get_typed_key_script(), at, types)
				var item: Variant = _element(value.get_typed_value_builtin(), value.get_typed_value_script(), at, types)
				type = key if _is_error(key) else item if _is_error(item) else {"map": [key, item]}
			var builtin:
				type = SCALARS.get(builtin, "%s: type %s cannot be saved" % [at, type_string(builtin)])
		if _is_error(type):
			return type
		fields.append({"name": property["name"], "type": type})
	types[name] = {"struct": fields}
	return ""


## The type of an element of a typed array or dictionary, or an error.
static func _element(builtin: int, script: Script, at: String, types: Dictionary) -> Variant:
	if builtin == TYPE_NIL:
		return "%s: untyped arrays and dictionaries cannot be saved, give them a type" % at
	if builtin == TYPE_OBJECT:
		return _ref(script, at, types)
	return SCALARS.get(builtin, "%s: type %s cannot be saved" % [at, type_string(builtin)])


## `{"ref": name}` of the `SaveData` class `script`, or an error.
static func _ref(script: Script, at: String, types: Dictionary) -> Variant:
	if script == null:
		return "%s: only SaveData classes with a class_name can be saved, not objects" % at
	var error := _add_class(script, types)
	return {"ref": script.get_global_name()} if error == "" else "%s: %s" % [at, error]


## Type errors are strings with `:`, type names never have one.
static func _is_error(type: Variant) -> bool:
	return type is String and type.contains(":")


## The diff from `old` to `new` with the root fields of `renames` renamed in `old`.
static func _diff_after_renames(old: String, new: String, renames: Dictionary) -> Dictionary:
	var schema: Dictionary = JSON.parse_string(old)
	for field in schema["types"].get(schema["root"].get("ref", ""), {}).get("struct", []):
		field["name"] = renames.get(field["name"], field["name"])
	var migration := SaveMigration.new()
	migration.version = 1
	migration.schema = JSON.stringify(schema)
	var upsave := Upsave.new()
	upsave.migrations = SaveMigrations.new()
	upsave.migrations.migrations = [migration] as Array[SaveMigration]
	return upsave.schema_diff(new).diff


## The code of `migration.gd` to `schema`: the root fields of `old` copied, the others set to their
## default in `root`.
static func _migration(old: Dictionary, schema: String, root: Script, renames: Dictionary, diff: Dictionary) -> String:
	var old_fields := {}
	for field in old["types"].get(old["root"].get("ref", ""), {}).get("struct", []):
		old_fields[renames.get(field["name"], field["name"])] = field
	var root_name := root.get_global_name()
	var changed: Dictionary = diff.get("types", {}).get(root_name, {}).get("struct", {}).get("changed", {})
	var defaults: Object = root.new()
	var lines := ["# Generated by upsave. Review the TODOs before committing.", "extends SaveMigration", ""]
	for name in diff.get("types", {}):
		if name != root_name:
			lines.append("# TODO: %s changed, convert its values in the fields that hold it." % name)
	lines.append_array(["", "func migrate(old: Dictionary) -> Dictionary:", "\treturn {"])
	for field in JSON.parse_string(schema)["types"][root_name]["struct"]:
		var name: String = field["name"]
		var from: Dictionary = old_fields.get(name, {})
		if not from.is_empty() and (not changed.has(name) or changed[name]["compatible"]):
			lines.append('\t\t"%s": old["%s"],' % [name, from["name"]])
			continue
		var todo := "new field" if from.is_empty() else "the type changed, the old value is lost"
		lines.append('\t\t"%s": %s,  # TODO: %s' % [name, _literal(defaults.get(name)), todo])
	lines.append("\t}")
	return "\n".join(lines) + "\n"


## `value` as GDScript code; typed collections become untyped, which `var_to_str` writes as code.
static func _literal(value: Variant) -> String:
	if value is Object:
		return "null"
	if value is Array or value is Dictionary:
		var plain: Variant = [] if value is Array else {}
		plain.assign(value)
		value = plain
	return var_to_str(value)


static func _write(path: String, text: String) -> String:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return "cannot write %s: %s" % [path, error_string(FileAccess.get_open_error())]
	file.store_string(text)
	return ""
