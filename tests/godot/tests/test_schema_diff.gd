extends TestCase

const LATEST := "res://upsave/migrations/0003_drop_legacy/schema.json"


## An `Upsave` whose only snapshot is the latest one of the test migrations.
func kit() -> Upsave:
	var migration := SaveMigration.new()
	migration.version = 1
	migration.name = "init"
	migration.schema = FileAccess.get_file_as_string(LATEST)
	var list: Array[SaveMigration] = [migration]
	var upsave := Upsave.new()
	upsave.migrations = SaveMigrations.new()
	upsave.migrations.migrations = list
	return upsave


## The latest snapshot with `from` replaced by `to`.
func current(from: String, to: String) -> String:
	return FileAccess.get_file_as_string(LATEST).replace(from, to)


func test_the_same_schema_has_no_differences() -> void:
	var result := kit().schema_diff(FileAccess.get_file_as_string(LATEST))
	check_eq(result.error, Upsave.OK, "diff: %s" % result.message)
	check_eq(result.diff, {}, "diff")
	done()


func test_a_narrowed_field_and_an_added_one() -> void:
	var schema := current(
		'{"name":"hp","type":"i64"}', '{"name":"hp","type":"i32"},{"name":"level","type":"u8"}'
	)
	var result := kit().schema_diff(schema)
	check_eq(result.error, Upsave.OK, "diff: %s" % result.message)
	var diff := result.diff
	check_eq(diff.get("destructive"), true, "destructive")
	check_eq(diff.get("types_added"), [], "types added")
	check_eq(diff.get("types_removed"), [], "types removed")
	check_eq(diff.get("types", {}).keys(), ["PlayerData"], "changed types")
	var fields: Dictionary = diff.get("types", {}).get("PlayerData", {}).get("struct", {})
	check_eq(fields.get("added"), [{"name": "level", "type": "u8"}], "added")
	check_eq(fields.get("removed"), [], "removed")
	check_eq(
		fields.get("changed"), {"hp": {"old": "i64", "new": "i32", "compatible": false}}, "changed"
	)
	check_eq(fields.get("reordered"), false, "reordered")
	check_eq(fields.get("renames"), [], "renames")
	done()


func test_a_removed_field_with_an_added_one_may_be_a_rename() -> void:
	var result := kit().schema_diff(current('"name":"hp"', '"name":"health"'))
	check_eq(result.error, Upsave.OK, "diff: %s" % result.message)
	var fields: Dictionary = result.diff.get("types", {}).get("PlayerData", {}).get("struct", {})
	check_eq(fields.get("renames"), [["hp", "health"]], "renames")
	check_eq(result.diff.get("destructive"), true, "destructive")
	done()


func test_an_invalid_schema_is_an_error() -> void:
	var result := kit().schema_diff('{"root":{"ref":"Missing"},"types":{}}')
	check_eq(result.error, Upsave.ERR_INVALID_SCHEMA, "error")
	check_eq(result.diff, {}, "diff")
	done()
