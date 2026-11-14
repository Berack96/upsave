use serde::Serialize;
use upsave::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    name: String,
    #[serde(rename = "health", skip)]
    hp: i32,
}

fn main() {}
