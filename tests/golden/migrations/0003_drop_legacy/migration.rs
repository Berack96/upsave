pub mod v2 {
    #[derive(upsave_derive::Frozen)]
    pub struct Player {
        pub name: String,
        pub hp: i32,
        pub legacy_score: u32,
        pub inventory: Vec<u32>,
    }
}

pub mod v3 {
    #[derive(upsave_derive::Frozen)]
    pub struct Player {
        pub name: String,
        pub hp: i32,
        pub inventory: Vec<u32>,
    }
}

pub const DESTRUCTIVE: bool = true;

pub fn migrate(old: v2::Player) -> v3::Player {
    v3::Player {
        name: old.name,
        hp: old.hp,
        inventory: old.inventory,
    }
}
