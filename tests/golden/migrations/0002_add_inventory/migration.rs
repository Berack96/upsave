pub mod v1 {
    #[derive(upsave_derive::Frozen)]
    pub struct Player {
        pub name: String,
        pub hp: i32,
        pub legacy_score: u32,
    }
}

pub mod v2 {
    #[derive(upsave_derive::Frozen)]
    pub struct Player {
        pub name: String,
        pub hp: i32,
        pub legacy_score: u32,
        pub inventory: Vec<u32>,
    }
}

pub const DESTRUCTIVE: bool = false;

pub fn migrate(old: v1::Player) -> v2::Player {
    v2::Player {
        name: old.name,
        hp: old.hp,
        legacy_score: old.legacy_score,
        inventory: Vec::new(),
    }
}
