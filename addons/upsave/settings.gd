## A settings file apart from the saves (audio, video, controls): JSON that a person can read and
## edit. Loading never fails: keys unknown to the class are ignored, missing ones or ones of the
## wrong type keep the default of the class, so a changed setting at worst goes back to its default.
class_name Settings
extends RefCounted


## A new instance of `type` with the values of the file at `path` that fit its properties.
static func load(path: String, type: Script) -> Object:
	var settings: Object = type.new()
	if not FileAccess.file_exists(path):
		return settings
	var parser := JSON.new()
	if parser.parse(FileAccess.get_file_as_string(path)) != OK or not parser.data is Dictionary:
		return settings
	var json: Dictionary = parser.data
	for property in _properties(settings):
		if json.has(property):
			_assign(settings, property, json[property])
	return settings


## Writes the exported properties of `settings` to `path`, replacing the file in one step.
static func save(path: String, settings: Object) -> Error:
	var json := {}
	for property in _properties(settings):
		json[property] = _encode(settings.get(property))
	var temporary := path + ".tmp"
	var file := FileAccess.open(temporary, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	file.store_string(JSON.stringify(json, "\t"))
	var error := file.get_error()
	file.close()
	# A file not written in full must not replace the good one.
	if error != OK:
		DirAccess.remove_absolute(temporary)
		return error
	return DirAccess.rename_absolute(temporary, path)


static func _properties(settings: Object) -> Array[String]:
	var names: Array[String] = []
	var wanted := PROPERTY_USAGE_SCRIPT_VARIABLE | PROPERTY_USAGE_STORAGE
	for property in settings.get_property_list():
		if property["usage"] & wanted == wanted:
			names.append(property["name"])
	return names


## Sets `value` if it fits the type of the property, element by element for typed collections.
static func _assign(settings: Object, property: String, value: Variant) -> void:
	var current: Variant = settings.get(property)
	match typeof(current):
		TYPE_ARRAY:
			if not value is Array:
				return
			var items: Array = current.duplicate()
			items.clear()
			for item in value:
				item = _fit(item, current.get_typed_builtin())
				if item == null:
					return
				items.append(item)
			settings.set(property, items)
		TYPE_DICTIONARY:
			if not value is Dictionary:
				return
			var entries: Dictionary = current.duplicate()
			entries.clear()
			var key_type: int = current.get_typed_key_builtin()
			for key in value:
				var k = _fit(_key(key, key_type), key_type)
				var v = _fit(value[key], current.get_typed_value_builtin())
				if k == null or v == null:
					return
				entries[k] = v
			settings.set(property, entries)
		_:
			value = _fit(value, typeof(current))
			if value != null:
				settings.set(property, value)


## A JSON object key, always a string, as a key of `type`.
static func _key(key: String, type: int) -> Variant:
	if type == TYPE_INT and key.is_valid_int():
		return key.to_int()
	if type == TYPE_STRING_NAME:
		return StringName(key)
	return key


## `value` as JSON: plain for the types JSON has, tagged by Godot for the others (never objects).
static func _encode(value: Variant) -> Variant:
	match typeof(value):
		TYPE_BOOL, TYPE_INT, TYPE_FLOAT, TYPE_STRING:
			return value
		TYPE_ARRAY:
			return value.map(_encode)
		TYPE_DICTIONARY:
			var encoded := {}
			for key in value:
				encoded[key] = _encode(value[key])
			return encoded
	return JSON.from_native(value)


## `value` read from JSON as `type`, or `null` if it is of another type. JSON reads every
## number as a float.
static func _fit(value: Variant, type: int) -> Variant:
	if type == TYPE_NIL or typeof(value) == type:
		return value
	if type == TYPE_INT and value is float and is_finite(value) and value == floorf(value):
		return int(value)
	if type == TYPE_FLOAT and value is int:
		return float(value)
	# Godot writes its other types as `{"type", ...}` or as a prefixed string like `"sn:name"`.
	if (value is Dictionary and value.has("type")) or value is String:
		var native: Variant = JSON.to_native(value)
		if typeof(native) == type:
			return native
	return null
