//! Deterministic cinematic screensaver: a fixed shot list (never randomized)
//! cycling wide system view -> Earth -> Jupiter -> Saturn rings -> Neptune
//! -> wide, holding each shot and blending smoothly between them. Only
//! bodies actually present in the loaded scenario get a shot. Helical and
//! Vortex representations stay on the wide shot throughout -- close-ups
//! would destroy the corkscrew/helix composition those views exist to show.

use glam::Vec3;

use super::camera::Camera;
use super::scale::{world_to_render, ScaleMode};
use super::scene::Representation;
use crate::sim::World;

const SHOT_HOLD_SECS: f32 = 6.0;
const TRANSITION_SECS: f32 = 2.0;
const WIDE_RADIUS: f32 = 24.0;
const WIDE_HEIGHT: f32 = 10.0;
const WIDE_ANGULAR_RATE: f32 = 0.004; // matches the previous fixed-orbit rate

#[derive(Clone, Copy)]
enum Shot {
    Wide,
    Closeup(&'static str),
    SaturnRings,
}

const SHOT_ORDER: [Shot; 5] = [
    Shot::Wide,
    Shot::Closeup("Earth"),
    Shot::Closeup("Jupiter"),
    Shot::SaturnRings,
    Shot::Closeup("Neptune"),
];

pub struct ShotDirector {
    elapsed: f32,
    wide_angle: f32,
}

impl Default for ShotDirector {
    fn default() -> Self {
        Self::new()
    }
}

impl ShotDirector {
    pub fn new() -> Self {
        Self {
            elapsed: 0.0,
            wide_angle: 0.0,
        }
    }

    /// Advance by one frame (nominal ~33ms tick, matching the interactive
    /// loop's frame budget) and return this frame's camera.
    pub fn tick(&mut self, world: &World, rep: Representation, mode: ScaleMode) -> Camera {
        const DT: f32 = 0.033;
        self.elapsed += DT;
        self.wide_angle += WIDE_ANGULAR_RATE;

        if matches!(rep, Representation::Helical | Representation::Vortex) {
            return self.wide_shot();
        }

        let present: Vec<&Shot> = SHOT_ORDER
            .iter()
            .filter(|s| shot_available(s, world))
            .collect();
        if present.is_empty() {
            return self.wide_shot();
        }
        let n = present.len();
        let cycle_len = SHOT_HOLD_SECS * n as f32;
        let t = self.elapsed % cycle_len;
        let idx = (t / SHOT_HOLD_SECS) as usize % n;
        let local_t = t % SHOT_HOLD_SECS;
        let cam_now = self.camera_for(present[idx], world, mode);

        if local_t < TRANSITION_SECS && n > 1 {
            let prev_idx = (idx + n - 1) % n;
            let cam_prev = self.camera_for(present[prev_idx], world, mode);
            let frac = (local_t / TRANSITION_SECS).clamp(0.0, 1.0);
            return blend(&cam_prev, &cam_now, frac);
        }
        cam_now
    }

    fn wide_shot(&self) -> Camera {
        Camera::looking_at_origin(Vec3::new(
            WIDE_RADIUS * self.wide_angle.cos(),
            WIDE_HEIGHT,
            WIDE_RADIUS * self.wide_angle.sin(),
        ))
    }

    fn camera_for(&self, shot: &Shot, world: &World, mode: ScaleMode) -> Camera {
        match shot {
            Shot::Wide => self.wide_shot(),
            Shot::Closeup(name) => {
                let i = world.find_body(name).expect("checked by shot_available");
                let c = world_to_render(mode, world.bodies[i].pos);
                Camera::looking_at(c + Vec3::new(0.0, 0.8, 2.2), c)
            }
            Shot::SaturnRings => {
                let i = world
                    .find_body("Saturn")
                    .expect("checked by shot_available");
                let c = world_to_render(mode, world.bodies[i].pos);
                // Low, near-edge-on angle: rings read as a line/ellipse, not
                // a flat disc, which is the point of this shot existing.
                Camera::looking_at(c + Vec3::new(0.0, 0.5, 2.6), c)
            }
        }
    }
}

fn shot_available(shot: &Shot, world: &World) -> bool {
    match shot {
        Shot::Wide => true,
        Shot::Closeup(name) => world.find_body(name).is_some(),
        Shot::SaturnRings => world.find_body("Saturn").is_some(),
    }
}

/// Blend two cameras by lerping position and look-at target (never yaw/pitch
/// directly -- that wraps discontinuously across +-pi).
fn blend(a: &Camera, b: &Camera, t: f32) -> Camera {
    let target_a = a.pos + a.forward() * 5.0;
    let target_b = b.pos + b.forward() * 5.0;
    Camera::looking_at(a.pos.lerp(b.pos, t), target_a.lerp(target_b, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::body::{Body, Kind};

    fn world_with(names: &[&str]) -> World {
        let bodies = names
            .iter()
            .map(|n| Body::new(*n, Kind::Planet, 1e24, 1e6))
            .collect();
        World::new(bodies, 6.674e-11, 3600.0, 1, 1e3)
    }

    #[test]
    fn missing_bodies_fall_back_to_wide_shot_only() {
        let world = world_with(&[]);
        let mut director = ShotDirector::new();
        // Run through more than one full nominal cycle; every returned
        // camera should be a wide-shot pose (same radius from origin).
        for _ in 0..(SHOT_HOLD_SECS as usize * 5 * 40) {
            let cam = director.tick(&world, Representation::Heliocentric, ScaleMode::Compressed);
            assert!(
                (cam.pos.length() - (WIDE_RADIUS * WIDE_RADIUS + WIDE_HEIGHT * WIDE_HEIGHT).sqrt())
                    .abs()
                    < 1e-3
            );
        }
    }

    #[test]
    fn vortex_representation_stays_wide_even_with_bodies_present() {
        let world = world_with(&["Earth", "Jupiter", "Saturn", "Neptune"]);
        let mut director = ShotDirector::new();
        for _ in 0..300 {
            let cam = director.tick(&world, Representation::Vortex, ScaleMode::Compressed);
            let expected_r = (WIDE_RADIUS * WIDE_RADIUS + WIDE_HEIGHT * WIDE_HEIGHT).sqrt();
            assert!((cam.pos.length() - expected_r).abs() < 1e-3);
        }
    }

    #[test]
    fn deterministic_pose_for_the_same_tick_count() {
        let world = world_with(&["Earth"]);
        let mut a = ShotDirector::new();
        let mut b = ShotDirector::new();
        let mut last_a = Vec3::ZERO;
        let mut last_b = Vec3::ZERO;
        for _ in 0..50 {
            last_a = a
                .tick(&world, Representation::Heliocentric, ScaleMode::Compressed)
                .pos;
            last_b = b
                .tick(&world, Representation::Heliocentric, ScaleMode::Compressed)
                .pos;
        }
        assert_eq!(last_a, last_b);
    }

    #[test]
    fn transitions_move_smoothly_not_in_a_single_jump() {
        let world = world_with(&["Earth", "Jupiter"]);
        let mut director = ShotDirector::new();
        // Run up to just before the first shot change (Wide -> Earth at
        // SHOT_HOLD_SECS) and capture positions either side of it.
        let ticks_per_sec = (1.0 / 0.033) as usize;
        let mut positions = Vec::new();
        for _ in 0..(ticks_per_sec * (SHOT_HOLD_SECS as usize + 3)) {
            positions.push(
                director
                    .tick(&world, Representation::Heliocentric, ScaleMode::Compressed)
                    .pos,
            );
        }
        // No single-frame position jump should be larger than a bounded step
        // -- a hard cut would show up as one huge delta between frames.
        let max_step = positions
            .windows(2)
            .map(|w| (w[1] - w[0]).length())
            .fold(0.0f32, f32::max);
        assert!(max_step < 2.0, "max per-frame camera jump = {max_step}");
    }
}
