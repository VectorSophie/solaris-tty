//! Velocity-Verlet (leapfrog) integrator: kick-drift-kick.
//!
//! Symplectic, so total energy error stays bounded over long runs instead of
//! drifting away — exactly what you want for stable orbits.

use super::body::Body;
use super::gravity::accelerations;
use super::world::GrParams;

// ponytail: the 1PN term is velocity-dependent, so velocity-Verlet is no longer
// strictly symplectic. The UI therefore labels Newtonian energy as a proxy when
// this restricted correction is enabled. J2 is conservative (a real scalar
// potential exists) but diagnostics::total_energy does not include its
// potential term, so a scenario with any body's `j2` set will show a small
// (~1e-5%, confirmed via --check on solar.toml) spurious "energy drift" in
// that diagnostic -- the integrator is fine, the accounting is incomplete.
/// Newtonian accelerations plus the optional 1PN GR correction and any
/// declared J2 oblateness or radiation pressure/P-R drag (both automatic
/// whenever a body has `j2`/`luminosity` set -- unlike GR, these need no
/// separate opt-in configuration).
pub fn forces(bodies: &[Body], g: f64, softening: f64, gr: Option<&GrParams>) -> Vec<[f64; 3]> {
    let mut acc = accelerations(bodies, g, softening);
    if let Some(p) = gr {
        super::gravity::add_gr_accelerations(&mut acc, bodies, g, p.c, p.source, &p.targets);
    }
    super::gravity::add_j2_accelerations(&mut acc, bodies, g);
    super::gravity::add_radiation_accelerations(&mut acc, bodies, super::units::C_LIGHT);
    acc
}

/// Advance `bodies` by one step of `dt` seconds.
///
/// `acc` is the acceleration at the *current* positions, passed in so the
/// caller can reuse the final acceleration of one step as the initial
/// acceleration of the next (one force evaluation per step, not two).
/// Returns the acceleration at the new positions.
pub fn leapfrog_step(
    bodies: &mut [Body],
    acc: &[[f64; 3]],
    dt: f64,
    g: f64,
    softening: f64,
    gr: Option<&GrParams>,
) -> Vec<[f64; 3]> {
    // Half kick + drift.
    for (b, a) in bodies.iter_mut().zip(acc) {
        for (k, acceleration) in a.iter().enumerate() {
            b.vel[k] += 0.5 * acceleration * dt;
            b.pos[k] += b.vel[k] * dt;
        }
    }

    // Recompute forces at new positions.
    let new_acc = forces(bodies, g, softening, gr);

    // Second half kick.
    for (b, a) in bodies.iter_mut().zip(&new_acc) {
        for (k, acceleration) in a.iter().enumerate() {
            b.vel[k] += 0.5 * acceleration * dt;
        }
    }

    new_acc
}
