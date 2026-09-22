//! Direct O(n^2) Newtonian gravity with Plummer softening.
//!
//! ponytail: O(n^2) direct sum. ~30 bodies = ~450 pairs/substep, nothing.
//! Add Barnes-Hut only if body count reaches thousands — a Solar System won't.

use super::body::{vec_len, Body};

/// Compute the gravitational acceleration on every body (m/s^2).
///
/// `softening` (m) is a Plummer length that removes the 1/r^2 singularity when
/// two bodies overlap; for real Solar-System separations it is negligible.
pub fn accelerations(bodies: &[Body], g: f64, softening: f64) -> Vec<[f64; 3]> {
    let n = bodies.len();
    let mut acc = vec![[0.0f64; 3]; n];
    let eps2 = softening * softening;

    for i in 0..n {
        for j in (i + 1)..n {
            let d = [
                bodies[j].pos[0] - bodies[i].pos[0],
                bodies[j].pos[1] - bodies[i].pos[1],
                bodies[j].pos[2] - bodies[i].pos[2],
            ];
            let r2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + eps2;
            let inv_r3 = 1.0 / (r2 * r2.sqrt()); // 1 / (r^2 + eps^2)^{3/2}

            // a_i gains +G m_j d / r^3 ; a_j gains the negative (Newton's 3rd).
            let s_i = g * bodies[j].mass * inv_r3;
            let s_j = g * bodies[i].mass * inv_r3;
            for (k, component) in d.iter().enumerate() {
                acc[i][k] += s_i * component;
                acc[j][k] -= s_j * component;
            }
        }
    }
    acc
}

/// Add the first-order post-Newtonian (Schwarzschild) correction from body
/// `source` onto each `target`'s acceleration, in place. This is the restricted
/// 1PN term (source recoil omitted — O(m_target/M)); it reproduces Mercury's
/// The corresponding analytic two-body formula gives ~42.98″/century for
/// Mercury; integrated secular precession is not asserted here.
///
///   a_GR = (GM/c²r³)·[ (4GM/r − v²)·r_vec + 4(r_vec·v)·v_vec ]
///
/// with r_vec, v_vec the target's position/velocity relative to `source`.
pub fn add_gr_accelerations(
    acc: &mut [[f64; 3]],
    bodies: &[Body],
    g: f64,
    c: f64,
    source: usize,
    targets: &[usize],
) {
    let gm = g * bodies[source].mass;
    let c2 = c * c;
    for &t in targets {
        if t == source {
            continue;
        }
        let r_vec = [
            bodies[t].pos[0] - bodies[source].pos[0],
            bodies[t].pos[1] - bodies[source].pos[1],
            bodies[t].pos[2] - bodies[source].pos[2],
        ];
        let v_vec = [
            bodies[t].vel[0] - bodies[source].vel[0],
            bodies[t].vel[1] - bodies[source].vel[1],
            bodies[t].vel[2] - bodies[source].vel[2],
        ];
        let r2 = r_vec[0] * r_vec[0] + r_vec[1] * r_vec[1] + r_vec[2] * r_vec[2];
        let r = r2.sqrt();
        if r == 0.0 {
            continue;
        }
        let v2 = v_vec[0] * v_vec[0] + v_vec[1] * v_vec[1] + v_vec[2] * v_vec[2];
        let rv = r_vec[0] * v_vec[0] + r_vec[1] * v_vec[1] + r_vec[2] * v_vec[2];
        let pref = gm / (c2 * r2 * r); // GM / (c² r³)
        let radial = 4.0 * gm / r - v2;
        for k in 0..3 {
            acc[t][k] += pref * (radial * r_vec[k] + 4.0 * rv * v_vec[k]);
        }
    }
}

/// Stylized ecliptic-frame spin-axis direction from a body's axial tilt
/// alone (no real reference longitude/azimuth -- the same simplification
/// `render::orientation::ApproximateObliquity` uses for its own fallback
/// bodies, kept independent here rather than importing the render layer
/// into the physics layer). Good enough for J2's leading-order effect on
/// orbital-plane precession; not a substitute for a body's real IAU pole.
fn stylized_spin_axis(axial_tilt_deg: f64) -> [f64; 3] {
    let t = axial_tilt_deg.to_radians();
    [t.sin(), 0.0, t.cos()]
}

/// Add J2 (oblateness) accelerations from every body with a declared `j2`
/// value onto every other body, in place. Source recoil is omitted (the
/// same restricted approximation the GR correction above already
/// documents) -- valid when the oblate source is far more massive than
/// what it perturbs, true for every case this applies to here.
///
///   a_J2 = (3 mu J2 Re^2 / (2 r^4)) * { [5(J.r_hat)^2 - 1] r_hat - 2(J.r_hat) J }
///
/// where `mu = G*M_source`, `Re` is the source's radius, `J` its spin-axis
/// unit vector, `r_hat` the unit vector from source to target.
pub fn add_j2_accelerations(acc: &mut [[f64; 3]], bodies: &[Body], g: f64) {
    for (s, source) in bodies.iter().enumerate() {
        let Some(j2) = source.j2 else { continue };
        let mu = g * source.mass;
        let re = source.radius;
        let spin = stylized_spin_axis(source.axial_tilt.unwrap_or(0.0));
        for (t, target) in bodies.iter().enumerate() {
            if t == s {
                continue;
            }
            let r_vec = [
                target.pos[0] - source.pos[0],
                target.pos[1] - source.pos[1],
                target.pos[2] - source.pos[2],
            ];
            let r2 = r_vec[0] * r_vec[0] + r_vec[1] * r_vec[1] + r_vec[2] * r_vec[2];
            if r2 == 0.0 {
                continue;
            }
            let r = r2.sqrt();
            let r_hat = [r_vec[0] / r, r_vec[1] / r, r_vec[2] / r];
            let j_dot_r = spin[0] * r_hat[0] + spin[1] * r_hat[1] + spin[2] * r_hat[2];
            let pref = 3.0 * mu * j2 * re * re / (2.0 * r2 * r2);
            let radial_coef = 5.0 * j_dot_r * j_dot_r - 1.0;
            for k in 0..3 {
                acc[t][k] += pref * (radial_coef * r_hat[k] - 2.0 * j_dot_r * spin[k]);
            }
        }
    }
}

/// Add combined radiation-pressure + Poynting-Robertson-drag accelerations
/// from every body with a declared `luminosity` onto every other body, in
/// place. Standard first-order (Robertson 1937) vector form, perfect
/// absorber assumed (Q_pr = 1, no reflectivity term):
///
///   a = (S sigma / (m c)) * [ (1 - v_r/c) r_hat - v/c ]
///
/// where `S = L / (4 pi r^2)` is the flux at the target, `sigma = pi
/// radius^2` the target's cross-sectional area, `v_r = v . r_hat` the
/// target's radial velocity (relative to the source), and `v` its full
/// relative velocity. The `r_hat` term is radiation pressure; the
/// velocity-dependent terms are Poynting-Robertson drag -- one combined
/// force, not two, matching how REBOUNDx's `radiation_forces` module
/// bundles them.
///
/// Negligible for planet-mass bodies (scales as 1/mass) and not applied to
/// anything in the bundled scenarios today -- no current Body is small/
/// light enough for this to matter, and the stylized asteroid belt is
/// deliberately non-gravitating and outside `World::bodies` entirely (see
/// docs/phase2-research-belt.md). Kept as a real, tested force module for
/// any future small-body population that needs it.
pub fn add_radiation_accelerations(acc: &mut [[f64; 3]], bodies: &[Body], c: f64) {
    for (s, source) in bodies.iter().enumerate() {
        let Some(l) = source.luminosity else { continue };
        for (t, target) in bodies.iter().enumerate() {
            if t == s {
                continue;
            }
            let r_vec = [
                target.pos[0] - source.pos[0],
                target.pos[1] - source.pos[1],
                target.pos[2] - source.pos[2],
            ];
            let r2 = r_vec[0] * r_vec[0] + r_vec[1] * r_vec[1] + r_vec[2] * r_vec[2];
            if r2 == 0.0 {
                continue;
            }
            let r = r2.sqrt();
            let r_hat = [r_vec[0] / r, r_vec[1] / r, r_vec[2] / r];
            let rel_vel = [
                target.vel[0] - source.vel[0],
                target.vel[1] - source.vel[1],
                target.vel[2] - source.vel[2],
            ];
            let v_r = rel_vel[0] * r_hat[0] + rel_vel[1] * r_hat[1] + rel_vel[2] * r_hat[2];
            let flux = l / (4.0 * std::f64::consts::PI * r2);
            let sigma = std::f64::consts::PI * target.radius * target.radius;
            let scale = flux * sigma / (target.mass * c);
            for k in 0..3 {
                acc[t][k] += scale * ((1.0 - v_r / c) * r_hat[k] - rel_vel[k] / c);
            }
        }
    }
}

/// Index of the body producing the strongest instantaneous acceleration on
/// `target`, or None if it is the only body. This is not an orbital-parent
/// inference: hierarchical systems can orbit a weaker nearby source.
pub fn strongest_acceleration_source(bodies: &[Body], target: usize, g: f64) -> Option<usize> {
    let mut best = None;
    let mut best_a = 0.0;
    for j in 0..bodies.len() {
        if j == target {
            continue;
        }
        let d = [
            bodies[j].pos[0] - bodies[target].pos[0],
            bodies[j].pos[1] - bodies[target].pos[1],
            bodies[j].pos[2] - bodies[target].pos[2],
        ];
        let r = vec_len(d);
        if r == 0.0 {
            continue;
        }
        let a = g * bodies[j].mass / (r * r);
        if a > best_a {
            best_a = a;
            best = Some(j);
        }
    }
    best
}
