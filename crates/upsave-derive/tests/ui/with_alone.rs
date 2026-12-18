use serde::Serialize;
use upsave_derive::Saveable;

#[derive(Saveable, Serialize)]
struct Player {
    #[upsave(opaque)]
    name: String,
}

fn main() {}
