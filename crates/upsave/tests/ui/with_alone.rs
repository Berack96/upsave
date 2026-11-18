use serde::Serialize;
use upsave::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    #[upsave(opaque)]
    name: String,
}

fn main() {}
