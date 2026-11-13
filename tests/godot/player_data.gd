class_name PlayerData
extends SaveData

@export var name: String
@export var hp: int = 100
@export var inventory: Array[int] = []
@export var position: Vector2
@export var pet: PetData
@export var stats: Dictionary[String, float] = {}
