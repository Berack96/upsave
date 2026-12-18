use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use upsave::{Compression, Meta, Migration, Migrations, Schema, Value, encode_dynamic};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn upsave(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_upsave"))
        .args(args)
        .current_dir(dir)
        // The test packages share one target folder, apart from the workspace's.
        .env("CARGO_TARGET_DIR", repo("target/cli-tests"))
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}\n{errors}");
    text
}

#[test]
fn inspect_prints_header_and_metadata() {
    let golden = repo("tests/golden/v1-player.sav");
    let text = stdout(&upsave(
        Path::new("."),
        &["inspect", golden.to_str().unwrap()],
    ));
    assert!(text.contains("schema version: 1"), "{text}");
    assert!(text.contains("compression: Fast"), "{text}");
    assert!(text.contains("slot name: Slot 1"), "{text}");
}

#[test]
fn verify_checks_the_digest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let mut bytes = fs::read(repo("tests/golden/v1-player.sav")).unwrap();
    fs::write(&path, &bytes).unwrap();
    stdout(&upsave(dir.path(), &["verify", "slot1.sav"]));

    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, &bytes).unwrap();
    let output = upsave(dir.path(), &["verify", "slot1.sav"]);
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("corrupted"), "{errors}");
}

#[test]
fn an_unknown_command_prints_the_usage() {
    let output = upsave(Path::new("."), &["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("makemigrations"));
}

const V1: &str = "
#[derive(upsave_derive::Saveable)]
pub struct Player {
    pub name: String,
    pub hp: i32,
    pub legacy_score: u32,
}
";

const V2: &str = "
#[derive(upsave_derive::Saveable)]
pub struct Player {
    pub name: String,
    pub hp: i64,
    pub inventory: Vec<u32>,
}
";

/// A package `package` whose library `game` has the saved type `game::Player`. Each test has its
/// own package name: the packages share a target folder.
fn game(package: &str, features: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let upsave = repo("crates/upsave").canonicalize().unwrap();
    let derive = repo("crates/upsave-derive").canonicalize().unwrap();
    let manifest = format!(
        "[package]\nname = {package:?}\nedition = \"2024\"\n\n[lib]\nname = \"game\"\n\n[dependencies]\nupsave = {{ path = {:?}, features = {features:?} }}\nupsave-derive = {{ path = {:?} }}\n",
        upsave.to_str().unwrap(),
        derive.to_str().unwrap()
    );
    fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
    // The versions of the workspace: no registry lookup.
    fs::copy(repo("Cargo.lock"), dir.path().join("Cargo.lock")).unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/lib.rs"), V1).unwrap();
    dir
}

/// A save of version 1 of `game`.
fn v1_save(game: &Path, name: &str) -> Vec<u8> {
    let json = fs::read_to_string(game.join("upsave/migrations/0001_init/schema.json")).unwrap();
    let v1 = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: Schema::from_json(&json).unwrap(),
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    let player = Value::Struct(
        [
            ("name".to_string(), Value::String(name.into())),
            ("hp".to_string(), Value::Int(30)),
            ("legacy_score".to_string(), Value::UInt(7)),
        ]
        .into(),
    );
    encode_dynamic(&player, &Meta::default(), Compression::Fast, &v1).unwrap()
}

#[test]
fn makemigrations_and_migrate_on_a_package() {
    let dir = game("game_migrate", &[]);
    let game = dir.path();
    stdout(&upsave(game, &["init", "game::Player"]));
    assert!(game.join("upsave/migrations").is_dir());
    assert!(game.join("build.rs").is_file());
    assert!(game.join("tests/upsave.rs").is_file());

    stdout(&upsave(game, &["makemigrations"]));
    let init = game.join("upsave/migrations/0001_init");
    assert!(init.join("schema.json").is_file());
    assert!(!init.join("migration.rs").exists());
    let text = stdout(&upsave(game, &["makemigrations"]));
    assert!(text.contains("No changes"), "{text}");

    // A field added, one removed and one widened.
    fs::write(game.join("src/lib.rs"), V2).unwrap();
    stdout(&upsave(game, &["makemigrations", "add_inventory"]));
    let step = game.join("upsave/migrations/0002_add_inventory");
    let migration = fs::read_to_string(step.join("migration.rs")).unwrap();
    assert!(
        migration.contains("pub const DESTRUCTIVE: bool = true;"),
        "{migration}"
    );
    assert!(migration.contains("hp: old.hp.into(),"), "{migration}");
    assert!(
        migration.contains("inventory: Default::default(), // TODO"),
        "{migration}"
    );

    let saves = game.join("saves");
    fs::create_dir(&saves).unwrap();
    let (ada, bob) = (v1_save(game, "Ada"), v1_save(game, "Bob"));
    fs::write(saves.join("ada.sav"), &ada).unwrap();
    fs::write(saves.join("bob.sav"), &bob).unwrap();

    let text = stdout(&upsave(
        game,
        &["migrate", "saves", "--dry-run", "--allow-destructive"],
    ));
    assert!(text.contains("ada.sav: version 1 -> 2"), "{text}");
    assert!(text.contains("bob.sav: version 1 -> 2"), "{text}");
    assert_eq!(fs::read(saves.join("ada.sav")).unwrap(), ada);
    assert_eq!(fs::read_dir(&saves).unwrap().count(), 2, "no backups");

    let output = upsave(game, &["migrate", "saves"]);
    assert!(!output.status.success(), "destructive without the flag");
    assert!(String::from_utf8_lossy(&output.stdout).contains("loses data"));
    assert_eq!(fs::read(saves.join("ada.sav")).unwrap(), ada);

    stdout(&upsave(game, &["migrate", "saves", "--allow-destructive"]));
    assert_eq!(fs::read(saves.join("ada.sav.v1.bak")).unwrap(), ada);
    let text = stdout(&upsave(game, &["inspect", "saves/ada.sav"]));
    assert!(text.contains("schema version: 2"), "{text}");
}

const V1_RENAMED: &str = "
#[derive(upsave_derive::Saveable)]
pub struct Player {
    pub name: String,
    #[upsave(renamed_from = \"hp\")]
    pub health: i32,
    pub legacy_score: u32,
}
";

#[test]
fn makemigrations_reads_the_declared_renames() {
    let dir = game("game_renames", &[]);
    let game = dir.path();
    stdout(&upsave(game, &["init", "game::Player"]));
    let text = stdout(&upsave(game, &["init", "game::Player"]));
    assert!(text.contains("build.rs exists, left as it is"), "{text}");
    fs::write(game.join("upsave/migrations/.gitkeep"), "").unwrap();
    stdout(&upsave(game, &["makemigrations"]));

    fs::write(game.join("src/lib.rs"), V1_RENAMED).unwrap();
    stdout(&upsave(game, &["makemigrations", "rename_hp"]));
    let migration =
        fs::read_to_string(game.join("upsave/migrations/0002_rename_hp/migration.rs")).unwrap();
    assert!(
        migration.contains("pub const DESTRUCTIVE: bool = false;"),
        "{migration}"
    );
    assert!(migration.contains("health: old.hp,"), "{migration}");

    let saves = game.join("saves");
    fs::create_dir(&saves).unwrap();
    fs::write(saves.join("ada.sav"), v1_save(game, "Ada")).unwrap();
    fs::write(saves.join("settings.cfg"), "volume = 3").unwrap();
    let text = stdout(&upsave(game, &["migrate", "saves"]));
    assert!(text.contains("ada.sav: version 1 -> 2"), "{text}");
    assert!(!text.contains("settings.cfg"), "{text}");

    let output = upsave(game, &["migrate", "missing"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing"));
}

#[cfg(feature = "glam")]
#[test]
fn makemigrations_preserves_glam_fields_when_migrating_a_save() {
    use glam::{Quat, Vec2, Vec3, Vec4};

    let dir = game("game_glam", &["glam"]);
    let game = dir.path();
    let manifest = game.join("Cargo.toml");
    let mut cargo = fs::read_to_string(&manifest).unwrap();
    cargo.push_str(
        "game_math = { package = \"glam\", version = \"0.34.3\", features = [\"serde\"] }\n",
    );
    fs::write(manifest, cargo).unwrap();

    let v1 = "
use game_math::{Quat, Vec2, Vec3, Vec4};

#[derive(upsave_derive::Saveable)]
pub struct Player {
    pub offset: Vec2,
    pub position: Vec3,
    pub tint: Vec4,
    pub rotation: Quat,
}
";
    let source = game.join("src/lib.rs");
    fs::write(&source, v1).unwrap();
    stdout(&upsave(game, &["init", "game::Player"]));
    stdout(&upsave(game, &["makemigrations"]));

    let json = fs::read_to_string(game.join("upsave/migrations/0001_init/schema.json")).unwrap();
    let header = upsave::Header {
        schema_version: 1,
        schema_hash: Schema::from_json(&json).unwrap().hash(),
        ..Default::default()
    };
    let offset = Vec2::new(1.0, -2.0);
    let position = Vec3::new(3.0, -4.0, 5.0);
    let tint = Vec4::new(0.25, 0.5, 0.75, 1.0);
    let rotation = Quat::from_rotation_x(1.0);
    let bytes = upsave::encode(
        &(offset, position, tint, rotation),
        &Meta::default(),
        &header,
    )
    .unwrap();
    fs::create_dir(game.join("saves")).unwrap();
    let save = game.join("saves/player.sav");
    fs::write(&save, bytes).unwrap();

    let v2 = v1.replace(
        "pub rotation: Quat,",
        "pub rotation: Quat,\n    pub score: u32,",
    );
    fs::write(source, v2).unwrap();
    stdout(&upsave(game, &["makemigrations", "add_score"]));
    stdout(&upsave(game, &["migrate", "saves"]));

    let loaded = upsave::decode::<(Vec2, Vec3, Vec4, Quat, u32)>(&fs::read(save).unwrap()).unwrap();
    assert_eq!(loaded.header.schema_version, 2);
    assert_eq!(loaded.value, (offset, position, tint, rotation, 0));
}
