//! Draw the world into the framebuffer: a starfield, shaded half-block spheres
//! for bodies, braille dots for trails, and labels.
//!
//! Bodies render into the framebuffer's pixel layer (2× vertical resolution) as
//! solid colour pixels whose brightness comes from a lit screen-space sphere
//! normal — a smooth shaded ball with a real terminator, not ASCII text.

use std::collections::VecDeque;

use crossterm::style::Color;
use glam::{Mat3, Mat4, Vec3, Vec4};

use super::belt;
use super::camera::Camera;
use super::framebuffer::FrameBuffer;
use super::orientation::{self, UniformOrientation};
use super::scale::{
    render_radius, render_vector_to_sim, sim_vector_to_render, world_to_render, ScaleMode,
};
use super::session::RenderOptions;
use super::starfield::Star;
use super::surface::{self, SurfaceModel};
use crate::sim::body::Kind;
use crate::sim::World;

const STAR_DEPTH: f32 = 1e-5; // behind everything, but > 0 so it composites
const STAR_DIST: f32 = 1.0e5; // effectively at infinity

/// Dark→bright ASCII ramp. Leading space keeps the unlit limb transparent,
/// giving a round silhouette and a real terminator.
const RAMP: &[u8] = b" .:-=+*#%@";

fn ramp_glyph(bright: f32) -> char {
    let i = (bright.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32).round() as usize;
    RAMP[i] as char
}

/// Reference frame / framing, orthogonal to `ScaleMode`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Representation {
    Heliocentric,
    Geocentric,
    TopDown,
    Helical,
    Synodic,
    Vortex,
}

impl Representation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Heliocentric => "heliocentric",
            Self::Geocentric => "geocentric",
            Self::TopDown => "top-down",
            Self::Helical => "helical",
            Self::Synodic => "co-rotating",
            Self::Vortex => "vortex",
        }
    }
    pub fn cycle(self) -> Self {
        match self {
            Self::Heliocentric => Self::TopDown,
            Self::TopDown => Self::Geocentric,
            Self::Geocentric => Self::Synodic,
            Self::Synodic => Self::Helical,
            Self::Helical => Self::Vortex,
            Self::Vortex => Self::Heliocentric,
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "heliocentric" => Some(Self::Heliocentric),
            "top-down" | "topdown" => Some(Self::TopDown),
            "geocentric" => Some(Self::Geocentric),
            "co-rotating" | "synodic" => Some(Self::Synodic),
            "helical" => Some(Self::Helical),
            "vortex" => Some(Self::Vortex),
            _ => None,
        }
    }
    pub fn is_topdown(self) -> bool {
        matches!(self, Self::TopDown)
    }
}

/// How a body's sphere is drawn. Orthogonal to `ScaleMode` and `Representation`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fill {
    Blocks, // shaded half-blocks in the 2×-vertical pixel layer (default)
    Ascii,  // brightness-ramp glyphs at cell resolution
    Text,   // the body's own name tiled over the disc, brightness-shaded
}

impl Fill {
    pub fn name(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::Ascii => "ascii",
            Self::Text => "text",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "blocks" => Some(Self::Blocks),
            "ascii" => Some(Self::Ascii),
            "text" => Some(Self::Text),
            _ => None,
        }
    }
    pub fn cycle(self) -> Self {
        match self {
            Self::Blocks => Self::Ascii,
            Self::Ascii => Self::Text,
            Self::Text => Self::Blocks,
        }
    }
}

/// Current visual quality levels that affect rendering complexity
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderQuality {
    /// Basic rendering - fast, minimal features
    Basic,
    /// Standard rendering - includes surface patterns, atmospheric references
    Standard,
    /// Advanced rendering - high detail surface features, lighting effects
    Advanced,
}

impl RenderQuality {
    pub fn name(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Standard => "standard",
            Self::Advanced => "advanced",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "basic" => Some(Self::Basic),
            "standard" => Some(Self::Standard),
            "advanced" => Some(Self::Advanced),
            _ => None,
        }
    }
    pub fn cycle(self) -> Self {
        match self {
            Self::Basic => Self::Standard,
            Self::Standard => Self::Advanced,
            Self::Advanced => Self::Basic,
        }
    }

    /// Rendering-effort parameters for this quality level. Quality only ever
    /// affects rendering effort — never physics, integration, or world state.
    pub fn params(self) -> QualityParams {
        match self {
            Self::Basic => QualityParams {
                star_count: 200,
                ring_segments: 48,
                trail_stride: 4,
                motion_tick_count: 0,
                ambient_light: 0.16,
                surface_features: false,
                belt_particle_count: 0,
            },
            Self::Standard => QualityParams {
                star_count: 500,
                ring_segments: 96,
                trail_stride: 2,
                motion_tick_count: 8,
                ambient_light: 0.10,
                surface_features: true,
                belt_particle_count: 120,
            },
            Self::Advanced => QualityParams {
                star_count: 900,
                ring_segments: 192,
                trail_stride: 1,
                motion_tick_count: 12,
                ambient_light: 0.06,
                surface_features: true,
                belt_particle_count: 250,
            },
        }
    }
}

/// Rendering-effort knobs for one [`RenderQuality`] level.
#[derive(Clone, Copy, Debug)]
pub struct QualityParams {
    pub star_count: usize,
    pub ring_segments: usize,
    pub trail_stride: usize,
    pub motion_tick_count: usize,
    pub ambient_light: f32,
    /// Whether to sample per-pixel surface identity (Earth land, Jupiter
    /// bands/GRS) at all. Basic skips it for speed and draws a flat sphere.
    pub surface_features: bool,
    /// Stylized main-belt particle count (see `render::belt`). Basic skips
    /// it entirely.
    pub belt_particle_count: usize,
}

// Correct helix: the Sun drifts ~230 km/s around the galaxy and the ecliptic is
// tipped ~60° to that motion, so the drift direction sits 30° off the ecliptic
// normal. Planets then trace true helices. HELIX_RATE is a purely visual scale.
const HELIX_DIR_SIM: [f64; 3] = [0.5, 0.0, 0.866_025_403_784];
// Preserve the original vortex preset's visual pitch: one recorded trail
// sample represented 21,600 s × 20 substeps at 2.2e-7 render units/s.
// Keeping this in sample space prevents physics timestep changes from silently
// shrinking or stretching the special representations.
const SPECIAL_TRAIL_STEP: f32 = 0.095_04;
// Debunked "vortex": drift straight up the ecliptic normal (orbits 90° to motion)
// plus a fake side-to-side corkscrew — the geometry the viral video shows.
const VORTEX_DIR_SIM: [f64; 3] = [0.0, 0.0, 1.0];
const CORKSCREW_AMP: f32 = 0.6; // render units of lateral weave
const CORKSCREW_FREQ: f32 = 6.0; // weaves per unit drift

/// Display-space drift axis for special representations.
pub fn representation_axis(rep: Representation) -> Option<Vec3> {
    match rep {
        Representation::Helical => Some(sim_vector_to_render(HELIX_DIR_SIM).normalize()),
        Representation::Vortex => Some(sim_vector_to_render(VORTEX_DIR_SIM).normalize()),
        _ => None,
    }
}

/// Display-only drift for a trail sample. `sample` and `newest` are trail
/// indices, making the visual independent of the simulation timestep.
fn drift_offset(rep: Representation, sample: f64, newest: f64) -> Vec3 {
    let age = (newest - sample).max(0.0) as f32;
    let d = -age * SPECIAL_TRAIL_STEP;
    match rep {
        Representation::Helical => representation_axis(rep).unwrap() * d,
        Representation::Vortex => {
            let phase = d * CORKSCREW_FREQ;
            let age_fraction = if newest > 0.0 {
                (age / newest as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cone = 0.25 + 0.75 * age_fraction;
            // (cos-1, sin) keeps the newest point (d=0) undisplaced.
            representation_axis(rep).unwrap() * d
                + Vec3::new(phase.cos() - 1.0, 0.0, phase.sin()) * CORKSCREW_AMP * cone
        }
        _ => Vec3::ZERO,
    }
}

/// Position interpolated from a (oldest -> newest) trail at `target_time`.
/// `None` only for an empty trail; times outside the recorded span clamp to
/// the nearest end.
fn interpolate_trail_at(trail: &VecDeque<([f64; 3], f64)>, target_time: f64) -> Option<[f64; 3]> {
    let &(first_pos, first_t) = trail.front()?;
    if target_time <= first_t {
        return Some(first_pos);
    }
    let mut prev = (first_pos, first_t);
    for &(pos, t) in trail.iter() {
        if t >= target_time {
            let (p0, t0) = prev;
            let (p1, t1) = (pos, t);
            let frac = if (t1 - t0).abs() < 1e-9 {
                0.0
            } else {
                (target_time - t0) / (t1 - t0)
            };
            return Some(std::array::from_fn(|k| p0[k] + (p1[k] - p0[k]) * frac));
        }
        prev = (pos, t);
    }
    Some(prev.0)
}

/// Equally spaced target times across a trail's recorded span, for the
/// equal-simulation-time motion markers below: their spacing directly
/// encodes orbital speed (closer together near periapsis, farther apart
/// near apoapsis) independent of how densely samples were recorded.
fn equal_time_targets(trail: &VecDeque<([f64; 3], f64)>, count: usize) -> Vec<f64> {
    if count == 0 || trail.len() < 2 {
        return Vec::new();
    }
    let t0 = trail.front().unwrap().1;
    let t1 = trail.back().unwrap().1;
    if t1 <= t0 {
        return Vec::new();
    }
    (1..=count)
        .map(|k| t0 + (t1 - t0) * k as f64 / (count as f64 + 1.0))
        .collect()
}

/// Per-star (view-space light direction, normalized weight) pairs lighting
/// `lit_pos`/`lit_center_render`, weighted by physical (simulation-space,
/// metres) inverse-square distance -- never the compressed render-space
/// distance, which would make a light's falloff depend on the display
/// scale mode. Weights sum to 1 so a single star reduces to the old
/// unweighted `max(N.L, 0)` term. Bodies with no luminous stars in the
/// scene (or that unluckily coincide with one) get an empty list, which the
/// caller treats as "fully ambient, no diffuse contribution".
///
/// ponytail: all stars are equally luminous (no per-body `light_intensity`
/// field) -- add one if a scenario ever needs unequal-brightness multi-star
/// lighting; the binary scenario this fixes has two comparable stars.
fn weighted_lights(
    world: &World,
    mode: ScaleMode,
    rep: Representation,
    ref_cur: Option<[f64; 3]>,
    cam: &Camera,
    lit_pos: [f64; 3],
    lit_center_render: Vec3,
) -> Vec<(Vec3, f32)> {
    let mut raw: Vec<(Vec3, f64)> = world
        .bodies
        .iter()
        .filter(|s| s.kind == Kind::Star)
        .filter_map(|star| {
            let dx = star.pos[0] - lit_pos[0];
            let dy = star.pos[1] - lit_pos[1];
            let dz = star.pos[2] - lit_pos[2];
            let dist2 = (dx * dx + dy * dy + dz * dz).max(1.0); // guard self-lit stars
            let star_render = world_to_render(mode, frame_world(rep, star.pos, ref_cur));
            let light_world = (star_render - lit_center_render).normalize_or_zero();
            let light_view = (cam.view()
                * Vec4::new(light_world.x, light_world.y, light_world.z, 0.0))
            .truncate()
            .normalize_or_zero();
            (light_view != Vec3::ZERO).then_some((light_view, 1.0 / dist2))
        })
        .collect();
    let total: f64 = raw.iter().map(|(_, w)| *w).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    for (_, w) in &mut raw {
        *w /= total;
    }
    raw.into_iter().map(|(v, w)| (v, w as f32)).collect()
}

/// Reference body index for representations that re-center or rotate on a body.
fn reference_index(rep: Representation, world: &World, selected: usize) -> Option<usize> {
    match rep {
        Representation::Geocentric => world.find_body("Earth"),
        Representation::Synodic => match world.bodies.get(selected) {
            Some(b) if b.kind != Kind::Star => Some(selected),
            _ => None,
        },
        _ => None,
    }
}

/// Apply the representation's world-space transform to a position, given the
/// reference body's world position at the relevant time (if any).
fn frame_world(rep: Representation, p: [f64; 3], reference: Option<[f64; 3]>) -> [f64; 3] {
    match rep {
        Representation::Geocentric => {
            let r = reference.unwrap_or([0.0; 3]);
            [p[0] - r[0], p[1] - r[1], p[2] - r[2]]
        }
        Representation::Synodic => match reference {
            // Rotate about the ecliptic normal so the reference sits at a fixed
            // angle — freezing it and the Sun to reveal resonances / Lagrange pts.
            Some(r) => {
                let a = -(r[1].atan2(r[0]));
                let (s, c) = a.sin_cos();
                [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
            }
            None => p,
        },
        _ => p,
    }
}

/// Project a render-space point to pixel space (W × 2·H). Returns (px, py,
/// inv_w) or None if behind the camera.
fn project(mvp: &Mat4, p: Vec3, w: f32, ph: f32) -> Option<(f32, f32, f32)> {
    let clip = *mvp * Vec4::new(p.x, p.y, p.z, 1.0);
    if clip.w <= 0.0001 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let px = (ndc.x + 1.0) * 0.5 * w;
    let py = (1.0 - ndc.y) * 0.5 * ph;
    Some((px, py, 1.0 / clip.w))
}

pub fn render(
    fb: &mut FrameBuffer,
    cam: &Camera,
    world: &World,
    selected: usize,
    stars: &[Star],
    belt: &[belt::Particle],
    options: RenderOptions,
) {
    let RenderOptions {
        scale: mode,
        representation: rep,
        fill,
        chrome: show_chrome,
        quality,
        epoch_jd,
    } = options;
    let params = quality.params();
    let jd = UniformOrientation::julian_date(epoch_jd, world.time);
    let (w, h) = fb.size();
    let (wf, phf) = (w as f32, (h * 2) as f32);
    let aspect = (w as f32 / h as f32) * 0.5; // pixels are square in this layer
    let mvp = cam.projection(aspect) * cam.view();

    // Representation framing: reference body (if any) and its current position.
    let ref_idx = reference_index(rep, world, selected);
    let ref_cur = ref_idx.map(|i| world.bodies[i].pos);

    // --- starfield (into the pixel layer, at infinity) ---
    for s in stars {
        let world_pt = cam.pos + s.dir * STAR_DIST;
        if let Some((px, py, _)) = project(&mvp, world_pt, wf, phf) {
            fb.write_pixel(px as i32, py as i32, s.color, STAR_DEPTH);
        }
    }

    // --- stylized main-belt particles: analytic Kepler positions, never
    // touching the gravity solver. Only drawn when a real Sun is present
    // (see render::belt) -- meaningless in scenarios like binary/jupiter. ---
    if let Some(sun) = world.bodies.iter().find(|b| b.name == "Sun") {
        let mu = world.g * sun.mass;
        let belt_col = dim(Color::Rgb {
            r: 170,
            g: 150,
            b: 120,
        });
        for p in belt {
            let pos = belt::position_at(p, mu, world.time);
            let rp = world_to_render(mode, frame_world(rep, pos, ref_cur));
            if let Some((px, py, iz)) = project(&mvp, rp, wf, phf) {
                fb.plot_braille((px * 2.0) as i32, (py * 2.0) as i32, iz, belt_col);
            }
        }
    }

    let up = cam.right().cross(cam.forward()).normalize_or_zero();
    let right = cam.right();

    // --- trails (braille), behind bodies ---
    for b in &world.bodies {
        if b.trail.is_empty() {
            continue;
        }
        let col = dim(body_color(&b.name, b.kind));
        let n = b.trail.len();
        for (i, (pos, _)) in b.trail.iter().enumerate() {
            if i % params.trail_stride != 0 && i < n * 3 / 4 {
                continue; // taper older points; quality controls how aggressively
            }
            // Reference body's position at this same trail time (aligned by age).
            let ref_at = ref_idx.map(|ri| {
                let rt = &world.bodies[ri].trail;
                let back = n - 1 - i;
                if rt.len() > back {
                    rt[rt.len() - 1 - back].0
                } else {
                    world.bodies[ri].pos
                }
            });
            let mut rp = world_to_render(mode, frame_world(rep, *pos, ref_at));
            rp += drift_offset(rep, i as f64, (n - 1) as f64);
            if let Some((px, py, iz)) = project(&mvp, rp, wf, phf) {
                fb.plot_braille((px * 2.0) as i32, (py * 2.0) as i32, iz, col);
            }
        }
    }

    // --- equal-simulation-time motion markers: speed made visible. Skipped
    // for Helical/Vortex, whose drift_offset displacement is keyed to
    // integer trail-sample age rather than real time -- these interpolated
    // points don't have one. The spec prefers a wide, undecorated
    // composition for those views anyway. ---
    if params.motion_tick_count > 0
        && !matches!(rep, Representation::Helical | Representation::Vortex)
    {
        for b in &world.bodies {
            let bright = body_color(&b.name, b.kind);
            for target_time in equal_time_targets(&b.trail, params.motion_tick_count) {
                let Some(pos) = interpolate_trail_at(&b.trail, target_time) else {
                    continue;
                };
                let ref_at = ref_idx
                    .and_then(|ri| interpolate_trail_at(&world.bodies[ri].trail, target_time))
                    .or(ref_cur);
                let rp = world_to_render(mode, frame_world(rep, pos, ref_at));
                if let Some((px, py, iz)) = project(&mvp, rp, wf, phf) {
                    fb.plot_braille((px * 2.0) as i32, (py * 2.0) as i32, iz, bright);
                }
            }
        }
    }

    // --- planetary rings (braille, in the planet's tilted equatorial plane) ---
    for b in &world.bodies {
        let (Some(ri), Some(ro)) = (b.ring_inner, b.ring_outer) else {
            continue;
        };
        let center = world_to_render(mode, frame_world(rep, b.pos, ref_cur));
        let rr = render_radius(mode, b);
        let tilt = b.axial_tilt.unwrap_or(0.0).to_radians() as f32;
        // Spin axis = Y tilted about X; ring plane basis (u, v) spans it.
        let u = Vec3::new(1.0, 0.0, 0.0);
        let v = Vec3::new(0.0, tilt.sin(), -tilt.cos());
        let col = scale(body_color(&b.name, b.kind), 0.85);
        for step in 0..3 {
            let f = ri as f32 + (ro as f32 - ri as f32) * step as f32 / 2.0;
            let radius = rr * f;
            for k in 0..params.ring_segments {
                let th = k as f32 / params.ring_segments as f32 * std::f32::consts::TAU;
                let p = center + (u * th.cos() + v * th.sin()) * radius;
                if let Some((px, py, iz)) = project(&mvp, p, wf, phf) {
                    fb.plot_braille((px * 2.0) as i32, (py * 2.0) as i32, iz, col);
                }
            }
        }
    }

    // --- bodies as shaded half-block spheres ---
    for (bi, b) in world.bodies.iter().enumerate() {
        let center = world_to_render(mode, frame_world(rep, b.pos, ref_cur));
        let (cx, cy, iz) = match project(&mvp, center, wf, phf) {
            Some(v) => v,
            None => continue,
        };
        let rr = render_radius(mode, b);
        let rx = edge_px(&mvp, center, right * rr, cx, cy, wf, phf).max(0.7);
        let ry = edge_px(&mvp, center, up * rr, cx, cy, wf, phf).max(0.7);

        let base = body_color(&b.name, b.kind);
        let emissive = b.kind == Kind::Star;
        let lights = weighted_lights(world, mode, rep, ref_cur, cam, b.pos, center);
        let diffuse = |normal: Vec3| -> f32 {
            lights
                .iter()
                .map(|(l, w)| w * normal.dot(*l).max(0.0))
                .sum()
        };

        // Surface identity: sampled per-pixel from body-fixed lat/lon, never
        // a screen-space decal. Only Earth/Jupiter have a real basis for it.
        let surface = params
            .surface_features
            .then(|| SurfaceModel::for_body_name(&b.name))
            .flatten()
            .map(|model| {
                let orient = match model {
                    SurfaceModel::Earth => orientation::EARTH_ORIENTATION,
                    SurfaceModel::Jupiter => orientation::JUPITER_ORIENTATION,
                };
                (model, orient)
            });
        // Camera-view -> render/world space (inverse of a pure rotation = transpose).
        let view_rot = Mat3::from_mat4(cam.view());

        let x0 = (cx - rx).floor() as i32;
        let x1 = (cx + rx).ceil() as i32;
        let y0 = (cy - ry).floor() as i32;
        let y1 = (cy + ry).ceil() as i32;
        match fill {
            Fill::Blocks => {
                for py in y0..=y1 {
                    for px in x0..=x1 {
                        let nx = (px as f32 + 0.5 - cx) / rx;
                        let ny = (py as f32 + 0.5 - cy) / ry;
                        let r2 = nx * nx + ny * ny;
                        if r2 > 1.0 {
                            continue;
                        }
                        let nz = (1.0 - r2).max(0.0).sqrt();
                        let color = if emissive {
                            // Hot core: lighten toward white near the centre.
                            mix(
                                base,
                                Color::Rgb {
                                    r: 255,
                                    g: 255,
                                    b: 255,
                                },
                                nz * 0.5,
                            )
                        } else {
                            let normal = Vec3::new(nx, -ny, nz); // screen y is down
                            let s = (params.ambient_light
                                + (1.0 - params.ambient_light) * diffuse(normal))
                            .clamp(0.0, 1.0);
                            let pixel_base = match &surface {
                                Some((model, orient)) => {
                                    let sim_normal =
                                        render_vector_to_sim(view_rot.transpose() * normal);
                                    let body_fixed = orient.body_fixed_direction(jd, sim_normal);
                                    let (lat, lon) = UniformOrientation::lat_lon_deg(body_fixed);
                                    surface::albedo(*model, lat, lon, jd)
                                }
                                None => base,
                            };
                            scale(pixel_base, s)
                        };
                        fb.write_pixel(px, py, color, iz);
                    }
                }
            }
            Fill::Ascii | Fill::Text => {
                // Cell resolution: the pixel layer is 2× taller than cells.
                let ccy = cy / 2.0;
                let cry = (ry / 2.0).max(0.5);
                let cx0 = (cx - rx).floor() as i32;
                let cx1 = (cx + rx).ceil() as i32;
                let cy0 = (ccy - cry).floor() as i32;
                let cy1 = (ccy + cry).ceil() as i32;
                let name: Vec<char> = b.name.chars().filter(|c| !c.is_whitespace()).collect();
                // ponytail: no depth sort between bodies in cell fills; overlapping
                // bodies draw in scenario order. Add a painter's sort if it shows.
                let mut ti = 0usize;
                for cyi in cy0..=cy1 {
                    for cxi in cx0..=cx1 {
                        let nx = (cxi as f32 + 0.5 - cx) / rx;
                        let ny = (cyi as f32 + 0.5 - ccy) / cry;
                        let r2 = nx * nx + ny * ny;
                        if r2 > 1.0 {
                            continue;
                        }
                        let nz = (1.0 - r2).max(0.0).sqrt();
                        let (bright, cell_base) = if emissive {
                            ((0.5 + 0.5 * nz).clamp(0.0, 1.0), base)
                        } else {
                            let normal = Vec3::new(nx, -ny, nz);
                            let s = (params.ambient_light
                                + (1.0 - params.ambient_light) * diffuse(normal))
                            .clamp(0.0, 1.0);
                            let cell_base = match &surface {
                                Some((model, orient)) => {
                                    let sim_normal =
                                        render_vector_to_sim(view_rot.transpose() * normal);
                                    let body_fixed = orient.body_fixed_direction(jd, sim_normal);
                                    let (lat, lon) = UniformOrientation::lat_lon_deg(body_fixed);
                                    surface::albedo(*model, lat, lon, jd)
                                }
                                None => base,
                            };
                            (s, cell_base)
                        };
                        let ch = match fill {
                            Fill::Ascii => ramp_glyph(bright),
                            Fill::Text => {
                                let c = if name.is_empty() {
                                    '?'
                                } else {
                                    name[ti % name.len()]
                                };
                                ti += 1;
                                c
                            }
                            Fill::Blocks => unreachable!(),
                        };
                        if ch != ' ' && fb.in_bounds(cxi, cyi) {
                            fb.write_str(
                                cxi as u16,
                                cyi as u16,
                                &ch.to_string(),
                                scale(cell_base, bright),
                                Color::Reset,
                            );
                        }
                    }
                }
            }
        }

        // Label near the body (skip tiny moons unless selected/educational).
        if show_chrome && (mode.labels_all() || b.kind != Kind::Moon || bi == selected) {
            let lx = (cx + rx + 1.0) as i32;
            let ly = (cy / 2.0) as i32; // pixel row → cell row
            if fb.in_bounds(lx, ly) {
                let lc = if bi == selected {
                    Color::White
                } else {
                    dim(base)
                };
                fb.write_str(lx as u16, ly as u16, &b.name, lc, Color::Reset);
            }
        }
    }
}

/// Pick the body whose projected centre is nearest a click at cell (`click_x`,
/// `click_y`), within a small radius. Returns its index.
#[allow(clippy::too_many_arguments)]
pub fn pick(
    cam: &Camera,
    world: &World,
    mode: ScaleMode,
    rep: Representation,
    selected: usize,
    w: u16,
    h: u16,
    click_x: u16,
    click_y: u16,
) -> Option<usize> {
    let (wf, phf) = (w as f32, (h * 2) as f32);
    let aspect = (w as f32 / h as f32) * 0.5;
    let mvp = cam.projection(aspect) * cam.view();
    let ref_cur = reference_index(rep, world, selected).map(|i| world.bodies[i].pos);
    let mut best: Option<(usize, f32)> = None;
    for (i, b) in world.bodies.iter().enumerate() {
        let rp = world_to_render(mode, frame_world(rep, b.pos, ref_cur));
        if let Some((px, py, _)) = project(&mvp, rp, wf, phf) {
            // Pixel → cell space (cell row = py/2).
            let dx = px - click_x as f32;
            let dy = py / 2.0 - click_y as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= 4.0 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                best = Some((i, d));
            }
        }
    }
    best.map(|(i, _)| i)
}

fn edge_px(mvp: &Mat4, center: Vec3, offset: Vec3, cx: f32, cy: f32, w: f32, ph: f32) -> f32 {
    match project(mvp, center + offset, w, ph) {
        Some((ex, ey, _)) => ((ex - cx).powi(2) + (ey - cy).powi(2)).sqrt(),
        None => 0.0,
    }
}

pub fn body_color(name: &str, kind: Kind) -> Color {
    match name {
        "Sun" => Color::Rgb {
            r: 255,
            g: 220,
            b: 90,
        },
        "Mercury" => Color::Rgb {
            r: 170,
            g: 160,
            b: 150,
        },
        "Venus" => Color::Rgb {
            r: 220,
            g: 190,
            b: 120,
        },
        "Earth" => Color::Rgb {
            r: 90,
            g: 150,
            b: 235,
        },
        "Mars" => Color::Rgb {
            r: 210,
            g: 100,
            b: 60,
        },
        "Jupiter" => Color::Rgb {
            r: 210,
            g: 170,
            b: 120,
        },
        "Saturn" => Color::Rgb {
            r: 225,
            g: 200,
            b: 140,
        },
        "Uranus" => Color::Rgb {
            r: 140,
            g: 220,
            b: 220,
        },
        "Neptune" => Color::Rgb {
            r: 90,
            g: 120,
            b: 230,
        },
        _ => match kind {
            Kind::Star => Color::Rgb {
                r: 255,
                g: 240,
                b: 200,
            },
            Kind::Moon => Color::Rgb {
                r: 180,
                g: 180,
                b: 180,
            },
            _ => Color::Rgb {
                r: 160,
                g: 200,
                b: 160,
            },
        },
    }
}

fn scale(c: Color, f: f32) -> Color {
    match c {
        Color::Rgb { r, g, b } => Color::Rgb {
            r: (r as f32 * f) as u8,
            g: (g as f32 * f) as u8,
            b: (b as f32 * f) as u8,
        },
        other => other,
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    match (a, b) {
        (
            Color::Rgb {
                r: r1,
                g: g1,
                b: b1,
            },
            Color::Rgb {
                r: r2,
                g: g2,
                b: b2,
            },
        ) => Color::Rgb {
            r: (r1 as f32 * (1.0 - t) + r2 as f32 * t) as u8,
            g: (g1 as f32 * (1.0 - t) + g2 as f32 * t) as u8,
            b: (b1 as f32 * (1.0 - t) + b2 as f32 * t) as u8,
        },
        _ => a,
    }
}

fn dim(c: Color) -> Color {
    scale(c, 0.5)
}

#[cfg(test)]
mod tests {
    use super::{
        drift_offset, equal_time_targets, interpolate_trail_at, representation_axis, Representation,
    };
    use std::collections::VecDeque;

    fn lateral_length(offset: glam::Vec3, axis: glam::Vec3) -> f32 {
        (offset - axis * offset.dot(axis)).length()
    }

    #[test]
    fn vortex_restores_the_original_long_trail_span() {
        let newest_sample = 220.0;
        let oldest = drift_offset(Representation::Vortex, 0.0, newest_sample);
        let axis = representation_axis(Representation::Vortex).unwrap();

        let axial_span = oldest.dot(axis).abs();
        assert!((axial_span - 20.9088).abs() < 0.001, "span = {axial_span}");
    }

    #[test]
    fn vortex_corkscrew_widens_into_a_cone() {
        let newest_sample = 220.0;
        let axis = representation_axis(Representation::Vortex).unwrap();
        let near = lateral_length(
            drift_offset(Representation::Vortex, 215.0, newest_sample),
            axis,
        );
        let far = lateral_length(
            drift_offset(Representation::Vortex, 6.0, newest_sample),
            axis,
        );

        assert!((0.30..0.34).contains(&near), "near radius = {near}");
        assert!((1.13..1.15).contains(&far), "far radius = {far}");
    }

    #[test]
    fn equal_time_targets_are_evenly_spaced_in_time_not_index() {
        // Irregular recording intervals: targets must still land at even
        // fractions of the real time span, independent of sample density.
        let trail: VecDeque<([f64; 3], f64)> = [(0.0, 0.0), (1.0, 5.0), (2.0, 6.0), (3.0, 100.0)]
            .into_iter()
            .map(|(x, t)| ([x, 0.0, 0.0], t))
            .collect();
        let targets = equal_time_targets(&trail, 3);
        assert_eq!(targets.len(), 3);
        assert!((targets[0] - 25.0).abs() < 1e-9, "{targets:?}");
        assert!((targets[1] - 50.0).abs() < 1e-9, "{targets:?}");
        assert!((targets[2] - 75.0).abs() < 1e-9, "{targets:?}");
    }

    #[test]
    fn interpolate_trail_at_linearly_blends_bracketing_samples() {
        let trail: VecDeque<([f64; 3], f64)> =
            VecDeque::from([([0.0, 0.0, 0.0], 0.0), ([10.0, 0.0, 0.0], 10.0)]);
        let mid = interpolate_trail_at(&trail, 4.0).unwrap();
        assert!((mid[0] - 4.0).abs() < 1e-9, "{mid:?}");
    }

    /// Kepler's second law made visible: equal-simulation-time markers must
    /// sit farther apart (in space) near periapsis than near apoapsis,
    /// since orbital speed peaks at periapsis.
    #[test]
    fn equal_time_marker_spacing_is_wider_at_periapsis_than_apoapsis() {
        let loaded = crate::scenario::from_str(crate::SOLAR_TOML).unwrap();
        let mut world = loaded.world;
        let mercury = world.find_body("Mercury").unwrap();
        // Coarsen for test speed -- shape of the orbit doesn't need the
        // scenario's fine integration substeps, just samples dense enough
        // to bracket periapsis/apoapsis.
        world.dt = 3600.0;
        world.substeps = 1;

        // Advance a bit over one full Mercury year, recording every step so
        // the trail densely covers periapsis and apoapsis alike.
        let mercury_year_steps = (88.0 * 86_400.0 / world.dt).ceil() as usize;
        for _ in 0..mercury_year_steps {
            world.advance();
            world.record_trails(mercury_year_steps + 10);
        }
        let trail = &world.bodies[mercury].trail;
        assert!(
            trail.len() > 100,
            "expected a dense trail, got {}",
            trail.len()
        );

        // Find the recorded times of min (periapsis) and max (apoapsis)
        // heliocentric distance.
        let dist = |p: &[f64; 3]| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        let (peri_t, apo_t) = {
            let mut peri = (f64::MAX, 0.0);
            let mut apo = (f64::MIN, 0.0);
            for &(p, t) in trail.iter() {
                let d = dist(&p);
                if d < peri.0 {
                    peri = (d, t);
                }
                if d > apo.0 {
                    apo = (d, t);
                }
            }
            (peri.1, apo.1)
        };

        let dt = 3600.0; // 1-hour half-step either side of each event
        let spacing_near = |center_t: f64| {
            let a = interpolate_trail_at(trail, center_t - dt).unwrap();
            let b = interpolate_trail_at(trail, center_t + dt).unwrap();
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };

        let peri_spacing = spacing_near(peri_t);
        let apo_spacing = spacing_near(apo_t);
        assert!(
            peri_spacing > apo_spacing,
            "periapsis spacing {peri_spacing} should exceed apoapsis spacing {apo_spacing}"
        );
    }
}
