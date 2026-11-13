## A settings file apart from the saves (audio, video, controls): JSON that a person can read and
## edit. Loading never fails: keys unknown to the class are ignored, missing ones or ones of the
## wrong type keep the default of the class, so a changed setting at worst goes back to its default.
class_name Settings
extends RefCounted


## A new instance of `type` with the values of the file at `path` that fit its properties.
static func load(path: String, type: Script) -> Object:
	return null


## Writes the exported properties of `settings` to `path`, replacing the file in one step.
static func save(path: String, settings: Object) -> Error:
	return FAILED
