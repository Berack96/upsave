//! GDExtension that exposes upsave to GDScript.

use godot::prelude::*;

mod classes;
mod convert;

struct UpsaveExtension;

#[gdextension]
unsafe impl ExtensionLibrary for UpsaveExtension {}
