use upsave_derive::Saveable;

#[derive(Saveable)]
struct Player {
    name: String,
    hp: i64,
    pet: Option<Pet>,
}

#[derive(Saveable)]
enum Pet {
    None,
    Cat { lives: u8 },
}

fn main() {}
