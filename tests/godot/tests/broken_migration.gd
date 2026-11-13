# A migration that returns data missing the fields of its schema.
extends SaveMigration


func migrate(_old: Dictionary) -> Dictionary:
	return {}
