#![forbid(unsafe_code)]
use upsave_derive::Saveable;

#[derive(Saveable)]
struct Player {
    name: String,
    hp: i32,
    pet: Option<Companion>,
}

#[derive(Saveable)]
#[upsave(name = "Pet")]
enum Companion {
    None,
    Cat { lives: u8 },
}

fn main() {}
