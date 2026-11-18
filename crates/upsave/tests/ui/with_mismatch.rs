use serde::Serialize;
use upsave::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    #[upsave(with = "NameDef")]
    #[serde(with = "Other")]
    name: String,
}

fn main() {}
