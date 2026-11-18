/// The test types are checked against the latest snapshot of the migrations next to them.
#[test]
fn derive_fails_when_a_type_changes_from_the_snapshot() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/unchanged.rs");
    cases.pass("tests/ui/named.rs");
    cases.compile_fail("tests/ui/changed.rs");
    cases.compile_fail("tests/ui/missing.rs");
    cases.compile_fail("tests/swapped/swapped.rs");
    cases.compile_fail("tests/ui/serde.rs");
    cases.compile_fail("tests/ui/serde_with.rs");
    cases.compile_fail("tests/ui/with_mismatch.rs");
    cases.compile_fail("tests/ui/with_alone.rs");
    cases.compile_fail("tests/ui/attribute.rs");
    cases.compile_fail("tests/names/same_name.rs");
    cases.compile_fail("tests/names/same_name_field.rs");
}

/// Foreign types are not reported as changed when they did not change.
#[cfg(feature = "glam")]
#[test]
fn foreign_fields_are_checked_against_the_snapshot() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/foreign_snapshot/unchanged.rs");
    cases.compile_fail("tests/foreign_snapshot/changed.rs");
}
