use upsave::Saveable;

#[derive(Saveable)]
#[upsave(renamed_from = "Hero")]
struct Player {
    name: String,
}

fn main() {}
