## Saves `data` in `slot` of `slots` every `interval_secs`, when the scene changes, when the game
## is closed and when the app is paused on mobile. The game keeps `data` and `meta` up to date.
class_name Autosave
extends Node

## After each automatic save.
signal saved(result: UpsaveResult)

var slots: SaveSlots
var slot := "autosave"
var data: SaveData
var meta := {}

## Seconds between two saves; `0` for none.
@export var interval_secs := 300.0
@export var on_scene_change := true
@export var on_quit := true
@export var on_pause := true


## Saves now; `null` without `slots` or `data`.
func save_now() -> UpsaveResult:
	return null
