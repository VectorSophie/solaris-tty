//! Scene framebuffer: a vcts-ttylib cell grid plus the layers the 3D renderer
//! draws into before compositing.
//!
//! * cells with a 1/z depth buffer (`>=`, later writes win ties): body discs
//!   in the text fills, labels and UI overlays (overlays use depth `f32::MAX`);
//! * a half-block pixel layer at width × 2·height with its own depth buffer:
//!   bodies and stars render here as square-ish colour pixels, then
//!   composite into ▀/▄ cells;
//! * a braille trail layer: 2×4 dots per cell, each cell keeping the colour
//!   of its nearest dot. Composited over bodies.
//!
//! Depth convention: larger = closer, cleared = 0.0. Terminal output and
//! diffing live in [`vcts_ttylib::output::Renderer`] (see `render::terminal`).

use vcts_ttylib::depth::{DepthBuffer, DepthTest};
use vcts_ttylib::output::Renderer;
use vcts_ttylib::raster::{compose_halfblock_depth, BrailleCanvas, PixelCanvas};
use vcts_ttylib::{Attrs, Cell, Color, ColorMode};

use super::palette;

pub struct FrameBuffer {
    cells: vcts_ttylib::FrameBuffer,
    cell_depth: DepthBuffer,
    pixels: PixelCanvas,
    pixel_depth: DepthBuffer,
    braille: BrailleCanvas,
}

impl FrameBuffer {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            cells: vcts_ttylib::FrameBuffer::new(width, height),
            cell_depth: DepthBuffer::new(width, height, DepthTest::GreaterEqual),
            pixels: PixelCanvas::for_halfblock(width, height),
            pixel_depth: DepthBuffer::new(width, height * 2, DepthTest::GreaterEqual),
            braille: BrailleCanvas::new(width, height),
        }
    }

    /// Pixel-space height for body/star rendering (2× cell height).
    #[inline]
    pub fn pixel_height(&self) -> u16 {
        self.pixels.height()
    }

    /// Depth-tested write into the half-block pixel layer. `px` in [0,W),
    /// `py` in [0,2·H). Non-positive depths never become visible.
    #[inline]
    pub fn write_pixel(&mut self, px: i32, py: i32, color: Color, depth: f32) {
        if depth > 0.0 && self.pixel_depth.test_and_set(px, py, depth) {
            self.pixels.set(px, py, color);
        }
    }

    /// Composite the pixel layer into cells as ▀/▄ half-blocks (top pixel = fg,
    /// bottom = bg, terminal default background for a lone pixel).
    /// Depth-tested against existing cells.
    pub fn composite_pixels(&mut self) {
        compose_halfblock_depth(
            &self.pixels,
            &self.pixel_depth,
            &mut self.cells,
            &mut self.cell_depth,
            0,
            0,
            Color::Default,
        );
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        *self = Self::new(width, height);
    }

    pub fn size(&self) -> (u16, u16) {
        self.cells.size()
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        let (w, h) = self.size();
        x >= 0 && y >= 0 && x < w as i32 && y < h as i32
    }

    /// Overlay write, ignores depth (UI panels, labels).
    pub fn write_overlay(&mut self, x: u16, y: u16, ch: char, fg: Color, bg: Color) {
        if self.in_bounds(x as i32, y as i32) {
            self.cells.put_char(x as i32, y as i32, ch, fg, bg);
            self.cell_depth.set(x as i32, y as i32, f32::MAX);
        }
    }

    /// Overlay string (one row, clipped; wide glyphs take two columns).
    pub fn write_str(&mut self, x: u16, y: u16, s: &str, fg: Color, bg: Color) {
        if !self.in_bounds(x as i32, y as i32) {
            return;
        }
        let end = self
            .cells
            .put_str(x as i32, y as i32, s, fg, bg, Attrs::NONE)
            .min(self.cells.width() as i32);
        for cx in x as i32..end {
            self.cell_depth.set(cx, y as i32, f32::MAX);
        }
    }

    /// Plot a braille sub-pixel. `sx`/`sy` are sub-pixel coords: sx in [0,2·W),
    /// sy in [0,4·H). Accumulates dots per cell, keeping the nearest depth.
    #[inline]
    pub fn plot_braille(&mut self, sx: i32, sy: i32, depth: f32, color: Color) {
        self.braille.plot_depth(sx, sy, color, depth);
    }

    /// Composite the braille trail layer into cells, depth-tested against the
    /// body discs already written. Call after bodies, before UI.
    pub fn composite_braille(&mut self) {
        self.braille
            .compose_depth(&mut self.cells, &mut self.cell_depth, 0, 0, Color::Default);
    }

    pub fn clear(&mut self) {
        self.cells.clear();
        self.cell_depth.clear();
        self.pixels.clear();
        self.pixel_depth.clear();
        self.braille.clear();
    }

    /// The composed cell grid (what the terminal renderer presents).
    pub fn cells(&self) -> &vcts_ttylib::FrameBuffer {
        &self.cells
    }

    /// Serialize the full frame as an ANSI string (24-bit colour), suitable
    /// for an asciinema cast or `.ansi` snapshot. Full-frame, not a diff:
    /// clears the screen and draws every non-blank cell. Palette colours are
    /// written as the fixed RGB values of [`palette::cast_rgb`].
    pub fn to_ansi(&self) -> String {
        let (w, h) = self.cells.size();
        let mut frame = vcts_ttylib::FrameBuffer::new(w, h);
        let rgb = |c: Color| match palette::cast_rgb(c) {
            Some((r, g, b)) => Color::Rgb(r, g, b),
            None => Color::Default,
        };
        for y in 0..h {
            for (x, cell) in self.cells.row(y).iter().enumerate() {
                // A wide glyph's continuation cell is rewritten with its base.
                if !cell.glyph.is_continuation() {
                    let mapped = Cell {
                        fg: rgb(cell.fg),
                        bg: rgb(cell.bg),
                        ..*cell
                    };
                    frame.set(x as i32, y as i32, mapped);
                }
            }
        }
        let mut out = Vec::new();
        Renderer::new(ColorMode::TrueColor)
            .with_synchronized_update(false)
            .render(&frame, &mut out);
        out.extend_from_slice(b"\x1b[0m");
        String::from_utf8(out).expect("renderer emits UTF-8")
    }

    /// Dump the current cells as a plain-text grid (chars only, no color).
    /// For headless verification without a real terminal.
    pub fn to_text(&self) -> String {
        self.cells.to_text()
    }
}
