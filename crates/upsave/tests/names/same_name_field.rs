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

#[derive(upsave::Saveable)]
struct Fight {
    player: player::Stats,
    enemies: Vec<enemy::Stats>,
}

fn main() {}
