## The saved state of the demo, version 2: version 1 had no inventory and no position.
class_name GameData
extends SaveData

@export var name := "Ada"
@export var level := 1
@export var gold := 0
@export var inventory: Array[String] = []
@export var position := Vector2.ZERO
