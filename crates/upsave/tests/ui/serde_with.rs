use serde::Serialize;
use upsave::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    #[serde(with = "Other")]
    name: String,
}

fn main() {}
