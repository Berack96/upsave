mod player {
    #[derive(upsave_derive::Saveable)]
    pub struct Stats {
        hp: u32,
    }
}

mod enemy {
    #[derive(upsave_derive::Saveable)]
    pub struct Stats {
        damage: f32,
    }
}

fn main() {}
