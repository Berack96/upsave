# A field of each type of the schema, for the round trips.
class_name TypedData
extends SaveData

@export var big: int
@export var small: int
@export var decimal: float
@export var single: float
@export var flag: bool
@export var text: String
@export var tag: StringName
@export var bytes: Array[int] = []
@export var names: Dictionary[int, String] = {}
@export var vector2: Vector2
@export var vector3: Vector3
@export var vector4: Vector4
@export var color: Color
@export var rect: Rect2
@export var rotation: Quaternion
@export var pet: PetData
@export var pets: Array[PetData] = []
@export var choices: Array[Dictionary] = []
