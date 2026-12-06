//! The Living Atlas viewer.
//!
//! Pure logic (camera, colour, painting, client state, prose) is testable natively;
//! everything touching the browser is compiled for wasm32 only.

pub mod atlas;
pub mod camera;
pub mod charts;
pub mod color;
pub mod paint;
pub mod prose;
pub mod state;

#[cfg(target_arch = "wasm32")]
pub mod app;
#[cfg(target_arch = "wasm32")]
pub mod engine;
#[cfg(target_arch = "wasm32")]
pub mod labels;
#[cfg(target_arch = "wasm32")]
pub mod pages;
#[cfg(target_arch = "wasm32")]
pub mod render;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
