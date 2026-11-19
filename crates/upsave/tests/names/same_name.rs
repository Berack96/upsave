mod player {
    #[derive(upsave::Saveable)]
    pub struct Stats {
        hp: u32,
    }
}

mod enemy {
    #[derive(upsave::Saveable)]
    pub struct Stats {
        damage: f32,
    }
}

fn main() {}
