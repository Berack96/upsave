//! GDExtension that exposes upsave to GDScript.

use godot::prelude::*;

mod classes;

struct UpsaveExtension;

#[gdextension]
unsafe impl ExtensionLibrary for UpsaveExtension {}
