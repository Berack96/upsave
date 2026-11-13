extends SaveMigration


func migrate(old: Dictionary) -> Dictionary:
	return {
		"name": old["name"],
		"hp": old["hp"],
		"legacy_score": old["legacy_score"],
		"inventory": [],
	}
