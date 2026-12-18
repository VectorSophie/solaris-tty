//! Terminal 3D rendering. Knows nothing about physics beyond reading body state.

pub mod belt;
pub mod camera;
pub mod earth_mask;
pub mod framebuffer;
pub mod orientation;
pub mod palette;
pub mod scale;
pub mod scene;
pub mod screensaver;
pub mod session;
pub mod starfield;
pub mod surface;
pub mod terminal;

pub use camera::Camera;
pub use framebuffer::FrameBuffer;
pub use vcts_ttylib::Color;
