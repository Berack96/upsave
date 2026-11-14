class_name GameSettings
extends SaveData

@export var volume: float = 0.8
@export var fullscreen: bool = false
@export var difficulty: int = 1
@export var language: String = "en"
@export var resolution: Vector2i = Vector2i(1280, 720)
@export var recent: Array[String] = []
@export var keys: Dictionary[String, int] = {}
@export var codes: Dictionary[int, StringName] = {}
@export var actions: Dictionary[StringName, int] = {}
