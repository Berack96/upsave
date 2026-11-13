# Base of the test scripts: `check` records a failure, `done` marks the end of a test.
class_name TestCase
extends RefCounted

var failures: Array[String] = []
var completed := false
## Empty folder for the files of the test.
var dir: String


func check(condition: bool, message: String) -> void:
	if not condition:
		failures.append(message)


func check_eq(actual: Variant, expected: Variant, message: String) -> void:
	if actual != expected:
		failures.append("%s: expected %s, got %s" % [message, expected, actual])


func done() -> void:
	completed = true
