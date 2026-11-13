extends SaveMigration


func migrate(old: Dictionary) -> Dictionary:
	return {
		"name": old["name"],
		"level": old["level"],
		"gold": old["gold"],
		"inventory": [],
		"position": Vector2.ZERO,
	}
