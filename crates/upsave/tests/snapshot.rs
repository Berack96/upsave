/// The types of `tests/ui` are checked against the latest snapshot in `tests/ui/upsave/migrations`.
#[test]
fn derive_fails_when_a_type_changes_from_the_snapshot() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/unchanged.rs");
    cases.compile_fail("tests/ui/changed.rs");
}
