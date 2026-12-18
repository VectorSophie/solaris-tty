//! Render-mode (Fill / chrome) checks via the headless `to_text()` grid.

use solaris_tty::render::scene::{Fill, RenderQuality, Representation};

#[test]
fn fill_name_from_name_cycle_roundtrip() {
    assert_eq!(Fill::from_name("ascii"), Some(Fill::Ascii));
    assert_eq!(Fill::from_name("text"), Some(Fill::Text));
    assert_eq!(Fill::from_name("blocks"), Some(Fill::Blocks));
    assert_eq!(Fill::from_name("nope"), None);
    assert_eq!(Fill::Blocks.name(), "blocks");
    // cycle visits all three and returns home.
    let mut f = Fill::Blocks;
    f = f.cycle();
    f = f.cycle();
    f = f.cycle();
    assert_eq!(f, Fill::Blocks);
}

use glam::Vec3;
use solaris_tty::render::scale::{sim_point_to_render, sim_vector_to_render, ScaleMode};
use solaris_tty::render::scene;
use solaris_tty::render::session::RenderOptions;
use solaris_tty::render::{camera::Camera, FrameBuffer};
use solaris_tty::SOLAR_TOML;

fn render_to_text(fill: Fill, show_chrome: bool) -> String {
    let world = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap().world;
    let mut fb = FrameBuffer::new(120, 40);
    // Empty starfield keeps the grid clean for substring assertions.
    let stars = solaris_tty::render::starfield::generate(0);
    let cam = Camera::looking_at_origin(Vec3::new(0.0, 16.0, 11.0));
    let sun = world.find_body("Sun").unwrap();
    fb.clear();
    scene::render(
        &mut fb,
        &cam,
        &world,
        sun,
        &stars,
        &[],
        RenderOptions {
            scale: ScaleMode::Compressed,
            representation: Representation::Heliocentric,
            fill,
            chrome: show_chrome,
            quality: RenderQuality::Standard,
            epoch_jd: 2_451_545.0,
        },
    );
    fb.composite_pixels();
    fb.composite_braille();
    fb.to_text()
}

#[test]
fn ascii_fill_draws_ramp_glyphs() {
    let t = render_to_text(Fill::Ascii, false);
    assert!(
        t.contains('@') || t.contains('#') || t.contains('%'),
        "expected ramp glyphs in ascii fill"
    );
}

#[test]
fn text_fill_draws_body_name_letters() {
    let t = render_to_text(Fill::Text, false);
    assert!(
        t.contains('S') || t.contains('u') || t.contains('n'),
        "expected Sun's letters in text fill"
    );
}

#[test]
fn chrome_off_hides_body_labels() {
    // Blocks fill emits letters only via labels, so the name is a clean probe.
    let with = render_to_text(Fill::Blocks, true);
    let without = render_to_text(Fill::Blocks, false);
    assert!(with.contains("Sun"), "label expected with chrome on");
    assert!(
        !without.contains("Sun"),
        "no labels expected with chrome off"
    );
}

#[test]
fn representation_from_name_cycle_includes_vortex() {
    assert_eq!(
        Representation::from_name("vortex"),
        Some(Representation::Vortex)
    );
    assert_eq!(Representation::Vortex.name(), "vortex");
    let mut r = Representation::Heliocentric;
    for _ in 0..6 {
        r = r.cycle();
    }
    assert_eq!(r, Representation::Heliocentric);
}

#[test]
fn helical_and_vortex_render_differently() {
    use glam::Vec3;
    use solaris_tty::render::scale::ScaleMode;
    use solaris_tty::render::scene::{self, Fill};
    use solaris_tty::render::{camera::Camera, FrameBuffer};
    use solaris_tty::SOLAR_TOML;

    let mut world = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap().world;
    for _ in 0..300 {
        world.advance();
        world.record_trails(400);
    }

    let shot = |rep| {
        let mut fb = FrameBuffer::new(120, 40);
        let stars = solaris_tty::render::starfield::generate(0);
        let cam = Camera::looking_at_origin(Vec3::new(0.0, 16.0, 11.0));
        fb.clear();
        scene::render(
            &mut fb,
            &cam,
            &world,
            0,
            &stars,
            &[],
            RenderOptions {
                scale: ScaleMode::Compressed,
                representation: rep,
                fill: Fill::Blocks,
                chrome: false,
                quality: RenderQuality::Standard,
                epoch_jd: 2_451_545.0,
            },
        );
        fb.composite_pixels();
        fb.composite_braille();
        fb.to_text()
    };
    assert_ne!(shot(Representation::Helical), shot(Representation::Vortex));
}

#[test]
fn coordinate_mapping_puts_ecliptic_north_up() {
    assert_eq!(
        sim_point_to_render([1.0, 2.0, 3.0]),
        Vec3::new(1.0, 3.0, 2.0)
    );
    assert_eq!(sim_vector_to_render([0.0, 0.0, 1.0]), Vec3::Y);
}

#[test]
fn representation_axes_have_declared_ecliptic_angles() {
    let vortex = scene::representation_axis(Representation::Vortex).unwrap();
    assert_eq!(vortex, Vec3::Y, "vortex must follow the ecliptic normal");

    let helix = scene::representation_axis(Representation::Helical).unwrap();
    let angle_to_plane = helix.y.abs().asin().to_degrees();
    assert!(
        (angle_to_plane - 60.0).abs() < 0.05,
        "helix angle to ecliptic plane = {angle_to_plane} degrees"
    );
}

#[test]
fn render_options_resolve_from_loaded_scenario() {
    use solaris_tty::render::session::RenderOptions;

    let loaded = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap();
    let options = RenderOptions::from_loaded(&loaded);
    assert_eq!(options.scale, ScaleMode::Compressed);
    assert_eq!(options.representation, Representation::Heliocentric);
    assert_eq!(options.fill, Fill::Blocks);
    assert!(options.chrome);
}

/// Renders Earth close-up at the given quality and returns the fg colors of
/// every lit (non-empty) pixel on its disc, as (r,g,b) tuples.
fn earth_closeup_pixel_colors(
    quality: solaris_tty::render::scene::RenderQuality,
) -> Vec<(u8, u8, u8)> {
    use solaris_tty::render::scale::{world_to_render, ScaleMode};
    use solaris_tty::sim::World;

    let loaded = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap();
    let full_world = loaded.world;
    let earth_body = full_world.bodies[full_world.find_body("Earth").unwrap()].clone();
    // Isolate Earth so no other body's disc can land in the same frame and
    // pollute the pixel-color sample; light source falls back to the origin,
    // which is where the real Sun sits in this heliocentric frame anyway.
    let world = World::new(
        vec![earth_body],
        full_world.g,
        full_world.dt,
        1,
        full_world.softening,
    );
    let earth = 0;
    let c = world_to_render(ScaleMode::Compressed, world.bodies[earth].pos);
    let cam = Camera::looking_at(c + Vec3::new(0.0, 0.8, 2.2), c);
    let options = RenderOptions {
        scale: ScaleMode::Compressed,
        representation: Representation::Heliocentric,
        fill: Fill::Blocks,
        chrome: false,
        quality,
        epoch_jd: 2_451_545.0,
    };
    let mut fb = FrameBuffer::new(120, 40);
    let stars = solaris_tty::render::starfield::generate(0);
    fb.clear();
    scene::render(&mut fb, &cam, &world, earth, &stars, &[], options);
    fb.composite_pixels();
    fb.cells()
        .cells()
        .iter()
        .filter_map(|cell| match cell.fg {
            solaris_tty::render::Color::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        })
        .collect()
}

#[test]
fn earth_shows_land_like_pixels_at_standard_quality_but_not_basic() {
    let is_land_like = |(_, g, b): (u8, u8, u8)| (g as f32) / (b as f32).max(1.0) > 1.5;

    let standard = earth_closeup_pixel_colors(solaris_tty::render::scene::RenderQuality::Standard);
    assert!(
        standard.iter().any(|&c| is_land_like(c)),
        "expected at least one land-colored pixel on Earth at Standard quality"
    );

    let basic = earth_closeup_pixel_colors(solaris_tty::render::scene::RenderQuality::Basic);
    assert!(
        !basic.iter().any(|&c| is_land_like(c)),
        "Basic quality should skip surface features and draw a flat sphere"
    );
}

/// Sum of pixel luminance on a planet-only world lit by `star_positions`
/// (each a sim-space [x,y,z] in metres), viewed edge-on so a star's own
/// hemisphere and its opposite are both visible.
fn planet_disc_luminance(star_positions: &[[f64; 3]]) -> f32 {
    use solaris_tty::render::scale::{world_to_render, ScaleMode};
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::World;

    let mut bodies = vec![Body::new("Rock", Kind::Planet, 5.97e24, 6.37e6)];
    for (i, pos) in star_positions.iter().enumerate() {
        let mut star = Body::new(format!("Star{i}"), Kind::Star, 1.989e30, 6.96e8);
        star.pos = *pos;
        bodies.push(star);
    }
    let world = World::new(bodies, 6.674e-11, 3600.0, 1, 1e3);
    let center = world_to_render(ScaleMode::Compressed, world.bodies[0].pos);
    // Looking along -Z at the planet: render X (sim X) spans left/right of
    // view, so stars placed on the sim X-axis light opposite screen halves.
    let cam = Camera::looking_at(center + Vec3::new(0.0, 0.3, 2.2), center);
    let options = RenderOptions {
        scale: ScaleMode::Compressed,
        representation: Representation::Heliocentric,
        fill: Fill::Blocks,
        chrome: false,
        quality: solaris_tty::render::scene::RenderQuality::Standard,
        epoch_jd: 2_451_545.0,
    };
    let mut fb = FrameBuffer::new(120, 40);
    let stars = solaris_tty::render::starfield::generate(0);
    fb.clear();
    scene::render(&mut fb, &cam, &world, 0, &stars, &[], options);
    fb.composite_pixels();
    fb.cells()
        .cells()
        .iter()
        .filter_map(|cell| match cell.fg {
            solaris_tty::render::Color::Rgb(r, g, b) => Some(r as f32 + g as f32 + b as f32),
            _ => None,
        })
        .sum()
}

#[test]
fn second_star_measurably_brightens_a_binary_lit_planet() {
    use solaris_tty::sim::units::AU;

    let one_star = planet_disc_luminance(&[[AU, 0.0, 0.0]]);
    // A second star on the opposite side lights the hemisphere the first
    // star leaves dark -- total disc luminance must go up, not stay flat.
    let two_stars = planet_disc_luminance(&[[AU, 0.0, 0.0], [-AU, 0.0, 0.0]]);
    assert!(
        two_stars > one_star * 1.05,
        "second star should measurably brighten the disc: one={one_star} two={two_stars}"
    );
}

#[test]
fn render_sessions_are_deterministic_for_equal_inputs() {
    use solaris_tty::render::session::{RenderOptions, RenderSession};

    let loaded = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap();
    let options = RenderOptions::from_loaded(&loaded);
    let camera = || Camera::looking_at_origin(Vec3::new(0.0, 16.0, 11.0));
    let mut first = RenderSession::new(80, 24, camera(), options, 0);
    let mut second = RenderSession::new(80, 24, camera(), options, 0);

    assert_eq!(
        first.render_text(&loaded.world, 0),
        second.render_text(&loaded.world, 0)
    );
}

#[test]
fn vortex_shape_is_independent_of_trail_timestamp_spacing() {
    use std::collections::VecDeque;

    let mut fast_history = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap().world;
    let mut slow_history = solaris_tty::scenario::from_str(SOLAR_TOML).unwrap().world;
    for (fast, slow) in fast_history
        .bodies
        .iter_mut()
        .zip(slow_history.bodies.iter_mut())
    {
        fast.trail = (0..220)
            .map(|i| (fast.pos, i as f64 * 72_000.0))
            .collect::<VecDeque<_>>();
        slow.trail = (0..220)
            .map(|i| (slow.pos, i as f64 * 432_000.0))
            .collect::<VecDeque<_>>();
    }
    fast_history.time = 220.0 * 72_000.0;
    slow_history.time = 220.0 * 432_000.0;

    let render = |world: &solaris_tty::sim::World| {
        let mut fb = FrameBuffer::new(120, 40);
        let stars = solaris_tty::render::starfield::generate(0);
        let cam = Camera::looking_at_origin(Vec3::new(0.0, 16.0, 11.0));
        scene::render(
            &mut fb,
            &cam,
            world,
            0,
            &stars,
            &[],
            RenderOptions {
                scale: ScaleMode::Compressed,
                representation: Representation::Vortex,
                fill: Fill::Blocks,
                chrome: false,
                quality: RenderQuality::Standard,
                epoch_jd: 2_451_545.0,
            },
        );
        fb.composite_pixels();
        fb.composite_braille();
        fb.to_text()
    };

    assert_eq!(render(&fast_history), render(&slow_history));
}
