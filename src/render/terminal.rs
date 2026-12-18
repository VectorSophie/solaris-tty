//! Terminal session and frame output, via vcts-ttylib.

use std::io::stdout;

use anyhow::Result;
use vcts_ttylib::output::{FrameStats, Renderer};
use vcts_ttylib::session::{self, crossterm_backend, SessionOptions};
use vcts_ttylib::ColorMode;

use super::framebuffer::FrameBuffer;

/// Active terminal session; restores the terminal on drop.
pub type Session = session::Session<crossterm_backend::CrosstermBackend>;

/// Restore the terminal before a panic prints, so a crash never leaves the
/// user in raw mode on the alternate screen.
pub fn install_panic_hook() {
    session::install_panic_hook(crossterm_backend::restore_if_active);
}

/// Raw mode, alternate screen, hidden cursor, mouse capture, cleared screen.
pub fn setup() -> Result<Session> {
    Ok(crossterm_backend::enter(
        SessionOptions::fullscreen().with_mouse(true),
    )?)
}

pub fn size() -> (u16, u16) {
    crossterm::terminal::size().unwrap_or((80, 24))
}

/// Differential frame output: only changed cells, one write per frame,
/// nothing when the frame is unchanged. Always 24-bit colour.
pub struct Output {
    renderer: Renderer,
}

impl Output {
    pub fn new() -> Self {
        Self {
            renderer: Renderer::new(ColorMode::TrueColor),
        }
    }

    pub fn flush(&mut self, fb: &FrameBuffer) -> Result<FrameStats> {
        Ok(self.renderer.present(fb.cells(), &mut stdout().lock())?)
    }
}

impl Default for Output {
    fn default() -> Self {
        Self::new()
    }
}
