use std::fs;
use std::path::{Path, PathBuf};

use upsave::{
    Error, HEADER_LEN, Header, Meta, Source, backup_path, decode, encode, load_or_recover,
    save_meta, write_atomic, write_with_backups,
};

fn save_file(n: u32) -> Vec<u8> {
    let meta = Meta {
        slot_name: format!("save {n}"),
        ..Meta::default()
    };
    encode(&n, &meta, &Header::default()).unwrap()
}

fn value_at(path: &Path) -> u32 {
    decode::<u32>(&fs::read(path).unwrap()).unwrap().value
}

fn corrupt(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(path, bytes).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn slot(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("slot1.sav")
}

#[test]
fn backup_path_appends_the_number() {
    let path = Path::new("saves/slot1.sav");
    assert_eq!(backup_path(path, 1), Path::new("saves/slot1.sav.bak1"));
    assert_eq!(backup_path(path, 12), Path::new("saves/slot1.sav.bak12"));
}

#[test]
fn write_atomic_creates_and_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    write_atomic(&path, b"first").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first");
    write_atomic(&path, b"second, longer").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second, longer");
    write_atomic(&path, b"3").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"3");
    assert_eq!(names(dir.path()), ["slot1.sav"], "no temporary file left");
}

#[test]
fn write_atomic_into_a_missing_folder_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing/slot1.sav");
    assert!(matches!(write_atomic(&path, b"x"), Err(Error::Io(_))));
}

#[test]
fn write_with_backups_rotates_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    for n in 1..=5 {
        write_with_backups(&path, &save_file(n), 3).unwrap();
    }
    assert_eq!(value_at(&path), 5);
    assert_eq!(value_at(&backup_path(&path, 1)), 4);
    assert_eq!(value_at(&backup_path(&path, 2)), 3);
    assert_eq!(value_at(&backup_path(&path, 3)), 2);
    assert_eq!(
        names(dir.path()),
        [
            "slot1.sav",
            "slot1.sav.bak1",
            "slot1.sav.bak2",
            "slot1.sav.bak3"
        ]
    );
}

#[test]
fn failed_backup_write_preserves_the_main_save_and_previous_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    write_with_backups(&path, &save_file(1), 1).unwrap();
    write_with_backups(&path, &save_file(2), 1).unwrap();
    fs::create_dir(dir.path().join("slot1.sav.bak1.tmp")).unwrap();

    assert!(matches!(
        write_with_backups(&path, &save_file(3), 1),
        Err(Error::Io(_))
    ));
    assert_eq!(value_at(&path), 2);
    assert_eq!(value_at(&backup_path(&path, 1)), 1);
}

#[test]
fn failed_new_save_write_preserves_main_and_all_backups_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    for n in 1..=4 {
        write_with_backups(&path, &save_file(n), 3).unwrap();
    }
    let before = [
        fs::read(&path).unwrap(),
        fs::read(backup_path(&path, 1)).unwrap(),
        fs::read(backup_path(&path, 2)).unwrap(),
        fs::read(backup_path(&path, 3)).unwrap(),
    ];
    // Block staging the new main temporary file.
    fs::create_dir(dir.path().join("slot1.sav.tmp")).unwrap();

    for n in 5..=8 {
        assert!(matches!(
            write_with_backups(&path, &save_file(n), 3),
            Err(Error::Io(_))
        ));
    }

    assert_eq!(fs::read(&path).unwrap(), before[0]);
    assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), before[1]);
    assert_eq!(fs::read(backup_path(&path, 2)).unwrap(), before[2]);
    assert_eq!(fs::read(backup_path(&path, 3)).unwrap(), before[3]);
}

#[test]
fn first_write_makes_no_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    write_with_backups(&path, &save_file(1), 3).unwrap();
    assert_eq!(names(dir.path()), ["slot1.sav"]);
}

#[test]
fn zero_backups_keeps_only_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    for n in 1..=3 {
        write_with_backups(&path, &save_file(n), 0).unwrap();
    }
    assert_eq!(value_at(&path), 3);
    assert_eq!(names(dir.path()), ["slot1.sav"]);
}

fn three_saves(dir: &tempfile::TempDir) -> PathBuf {
    let path = slot(dir);
    for n in 1..=3 {
        write_with_backups(&path, &save_file(n), 2).unwrap();
    }
    path
}

#[test]
fn load_or_recover_loads_a_valid_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    let (loaded, source) = load_or_recover::<u32>(&path, 2).unwrap();
    assert_eq!(loaded.value, 3);
    assert_eq!(loaded.meta.slot_name, "save 3");
    assert_eq!(source, Source::Main);
}

#[test]
fn load_or_recover_returns_the_most_recent_valid_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    corrupt(&path);
    let (loaded, source) = load_or_recover::<u32>(&path, 2).unwrap();
    assert_eq!((loaded.value, source), (2, Source::Backup(1)));

    corrupt(&backup_path(&path, 1));
    let (loaded, source) = load_or_recover::<u32>(&path, 2).unwrap();
    assert_eq!((loaded.value, source), (1, Source::Backup(2)));
}

#[test]
fn load_or_recover_uses_a_backup_when_the_file_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    fs::remove_file(&path).unwrap();
    let (loaded, source) = load_or_recover::<u32>(&path, 2).unwrap();
    assert_eq!((loaded.value, source), (2, Source::Backup(1)));
}

#[test]
fn load_or_recover_looks_only_at_the_given_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    corrupt(&path);
    corrupt(&backup_path(&path, 1));
    let result = load_or_recover::<u32>(&path, 1);
    assert!(matches!(result, Err(Error::DigestMismatch)), "{result:?}");
}

#[test]
fn load_or_recover_returns_the_error_of_the_file_when_nothing_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    corrupt(&path);
    corrupt(&backup_path(&path, 1));
    fs::remove_file(backup_path(&path, 2)).unwrap();
    let result = load_or_recover::<u32>(&path, 2);
    assert!(matches!(result, Err(Error::DigestMismatch)), "{result:?}");

    let missing = dir.path().join("never-saved.sav");
    let result = load_or_recover::<u32>(&missing, 2);
    assert!(
        matches!(&result, Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound),
        "{result:?}"
    );
}

#[test]
fn load_or_recover_does_not_touch_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    corrupt(&path);
    let before = fs::read(&path).unwrap();
    load_or_recover::<u32>(&path, 2).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(value_at(&backup_path(&path, 1)), 2);
}

fn payload(bytes: &[u8]) -> &[u8] {
    let meta_len = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    &bytes[HEADER_LEN + meta_len..]
}

#[test]
fn save_meta_changes_only_the_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    write_atomic(&path, &save_file(7)).unwrap();
    let before = fs::read(&path).unwrap();

    let meta = Meta {
        slot_name: "Renamed slot".into(),
        play_time_secs: 99,
        ..Meta::default()
    };
    save_meta(&path, &meta).unwrap();

    let after = fs::read(&path).unwrap();
    assert_eq!(payload(&after), payload(&before));
    let loaded = decode::<u32>(&after).unwrap();
    assert_eq!(loaded.meta, meta);
    assert_eq!(loaded.value, 7);
    assert_eq!(names(dir.path()), ["slot1.sav"]);
}

#[test]
fn save_meta_leaves_a_corrupted_file_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = slot(&dir);
    write_atomic(&path, &save_file(7)).unwrap();
    corrupt(&path);
    let before = fs::read(&path).unwrap();
    let result = save_meta(&path, &Meta::default());
    assert!(matches!(result, Err(Error::DigestMismatch)), "{result:?}");
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn save_meta_on_a_missing_file_fails() {
    let dir = tempfile::tempdir().unwrap();
    let result = save_meta(slot(&dir), &Meta::default());
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
}

#[test]
fn a_corrupted_file_does_not_push_out_the_good_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = three_saves(&dir);
    corrupt(&path);
    write_with_backups(&path, &save_file(4), 2).unwrap();
    assert_eq!(value_at(&path), 4);
    assert_eq!(value_at(&backup_path(&path, 1)), 2);
    assert_eq!(value_at(&backup_path(&path, 2)), 1);
}
