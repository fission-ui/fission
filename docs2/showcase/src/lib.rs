//! The docs site supplies the frame, navigation and progressive disclosure.
//! One WebApp owns all input, resources and host effects inside the frame.
pub mod catalog;

#[cfg(target_arch = "wasm32")]
mod web;
