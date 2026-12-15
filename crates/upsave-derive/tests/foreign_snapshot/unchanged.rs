use serde::{Deserialize, Serialize};
use upsave_derive::Saveable;

mod foreign {
    pub struct Point {
        pub x: f32,
        pub y: f32,
    }
}

#[derive(Saveable, Serialize, Deserialize)]
#[upsave(remote = "foreign::Point")]
#[serde(remote = "foreign::Point")]
struct PointDef {
    x: f32,
    y: f32,
}

#[derive(Saveable, Serialize, Deserialize)]
struct Hero {
    #[upsave(with = "PointDef")]
    #[serde(with = "PointDef")]
    pos: foreign::Point,
    #[upsave(opaque)]
    #[serde(with = "upsave::opaque")]
    blob: Vec<String>,
    dir: glam::Vec3,
    path: Vec<glam::Vec2>,
}

fn main() {}
