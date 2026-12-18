use upsave_derive::Saveable;

#[derive(Saveable)]
struct Player {
    pet: Option<Toy>,
}

#[derive(Saveable)]
struct Pet {
    lives: u8,
}

#[derive(Saveable)]
struct Toy {
    lives: u8,
}

fn main() {}
