use serde::Serialize;
use upsave_derive::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    #[serde(with = "Other")]
    name: String,
}

fn main() {}
