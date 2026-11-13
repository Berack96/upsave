extends SaveMigration


func migrate(old: Dictionary) -> Dictionary:
	return {
		"name": old["name"],
		"hp": old["hp"],
		"inventory": old["inventory"],
		"position": Vector2.ZERO,
		"pet": null,
		"stats": {},
	}
