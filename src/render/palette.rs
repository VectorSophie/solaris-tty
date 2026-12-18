//! Named terminal colours used by the scene and UI.
//!
//! These are the 256-colour palette indices crossterm used for its named
//! colours (`Grey` = 7, `DarkGrey` = 8, ...), so the interactive output is
//! unchanged. Scene colours are 24-bit `Color::Rgb`.

use vcts_ttylib::Color;

pub const BLACK: Color = Color::Indexed(0);
pub const GREY: Color = Color::Indexed(7);
pub const DARK_GREY: Color = Color::Indexed(8);
pub const YELLOW: Color = Color::Indexed(11);
pub const WHITE: Color = Color::Indexed(15);

/// Fixed RGB used for palette colours in casts and `.ansi` snapshots (which
/// are always 24-bit), or `None` for the terminal default.
pub fn cast_rgb(c: Color) -> Option<(u8, u8, u8)> {
    match c {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Default => None,
        Color::Indexed(0) => Some((0, 0, 0)),
        Color::Indexed(15) => Some((235, 235, 235)),
        Color::Indexed(7) => Some((150, 150, 150)),
        Color::Indexed(8) => Some((80, 80, 80)),
        Color::Indexed(11) => Some((230, 210, 90)),
        Color::Indexed(_) => Some((200, 200, 200)),
    }
}
