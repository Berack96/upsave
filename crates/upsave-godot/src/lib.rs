//! GDExtension that exposes upsave to GDScript.

use godot::prelude::*;

mod classes;
mod convert;
mod worker;

struct UpsaveExtension;

#[gdextension]
unsafe impl ExtensionLibrary for UpsaveExtension {
    fn on_stage_deinit(stage: InitStage) {
        if stage == InitStage::Scene {
            classes::shutdown_background_saves();
        }
    }
}
