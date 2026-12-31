//! Audience styles are local to a display. They modify only compiled output
//! layers, never the live master scene, operator slide data or stage view.
mod model;
mod panel;
mod render;
#[cfg(test)]
mod tests;

pub use model::{Canvas, Fit, Style, Template as StyleTemplate};
pub use panel::{Action, Editor};
pub use render::Renderer;
