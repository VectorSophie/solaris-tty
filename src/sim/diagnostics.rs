//! Conserved-quantity diagnostics: total momentum and total energy.
//! Used by the debug trace mode and `--bench` to show integrator quality.

use super::body::{vec_len, Body};
use super::World;

/// Total linear momentum, kg·m/s (should stay ~constant).
pub fn total_momentum(bodies: &[Body]) -> [f64; 3] {
    let mut p = [0.0; 3];
    for b in bodies {
        for (component, velocity) in p.iter_mut().zip(b.vel) {
            *component += b.mass * velocity;
        }
    }
    p
}

/// Total energy = kinetic + gravitational potential, joules.
pub fn total_energy(bodies: &[Body], g: f64, softening: f64) -> f64 {
    let mut ke = 0.0;
    for b in bodies {
        let v = b.speed();
        ke += 0.5 * b.mass * v * v;
    }
    let mut pe = 0.0;
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let d = [
                bodies[j].pos[0] - bodies[i].pos[0],
                bodies[j].pos[1] - bodies[i].pos[1],
                bodies[j].pos[2] - bodies[i].pos[2],
            ];
            let softened_r = (vec_len(d).powi(2) + softening.powi(2)).sqrt();
            if softened_r > 0.0 {
                pe -= g * bodies[i].mass * bodies[j].mass / softened_r;
            }
        }
    }
    ke + pe
}

/// Energy drift as a percentage of an earlier reference energy.
pub fn energy_drift_pct(current: f64, reference: f64) -> f64 {
    if reference == 0.0 {
        return 0.0;
    }
    (current - reference) / reference.abs() * 100.0
}

/// Total separation (summed over all bodies) between two worlds' positions,
/// metres. Used by [`shadow_divergence`] to measure how far a perturbed
/// "shadow" trajectory has drifted from the original.
fn total_separation(a: &[Body], b: &[Body]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            let d = [
                x.pos[0] - y.pos[0],
                x.pos[1] - y.pos[1],
                x.pos[2] - y.pos[2],
            ];
            vec_len(d)
        })
        .sum()
}

/// One sample of the shadow-trajectory divergence: elapsed sim time and the
/// summed body-position separation from the unperturbed run at that time.
#[derive(Debug, Clone, Copy)]
pub struct DivergenceSample {
    pub time: f64,
    pub separation: f64,
}

/// Run two copies of `world` forward -- one unperturbed, one with
/// `perturbed_body`'s position nudged by `perturbation_m` along x -- for
/// `steps` advances, sampling their separation every `sample_every` steps.
/// This is the standard cheap proxy for a full Lyapunov-exponent
/// computation: exponential growth in the sampled separation indicates a
/// chaotic configuration (see `unstable.toml`/`kozai.toml`); bounded or
/// linear growth indicates a stable one.
///
/// `perturbation_m` must be large enough to survive f64 rounding at the
/// body's actual position magnitude (~1e11 m for an AU-scale orbit has a
/// ULP of ~3e-5 m, so a "nanometre nudge" is silently a no-op -- something
/// in the 0.1-10 m range is both physically negligible and numerically real).
pub fn shadow_divergence(
    world: &World,
    perturbed_body: usize,
    perturbation_m: f64,
    steps: u32,
    sample_every: u32,
) -> Vec<DivergenceSample> {
    let mut original = world.clone();
    let mut shadow = world.clone();
    shadow.bodies[perturbed_body].pos[0] += perturbation_m;

    let mut samples = Vec::new();
    for step in 0..steps {
        if step % sample_every.max(1) == 0 {
            samples.push(DivergenceSample {
                time: original.time,
                separation: total_separation(&original.bodies, &shadow.bodies),
            });
        }
        original.advance();
        shadow.advance();
    }
    samples
}

/// Fit `ln(separation)` linearly against time across `samples` (skipping any
/// non-positive separations, which can't be logged) and return the slope --
/// an estimated Lyapunov exponent, 1/s. A clearly positive slope means
/// exponential (chaotic) divergence; near zero or negative means the
/// perturbation stayed bounded (stable). `None` if fewer than two usable
/// samples exist.
pub fn lyapunov_exponent_estimate(samples: &[DivergenceSample]) -> Option<f64> {
    let pts: Vec<(f64, f64)> = samples
        .iter()
        .filter(|s| s.separation > 0.0)
        .map(|s| (s.time, s.separation.ln()))
        .collect();
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len() as f64;
    let mean_t: f64 = pts.iter().map(|(t, _)| t).sum::<f64>() / n;
    let mean_ln: f64 = pts.iter().map(|(_, l)| l).sum::<f64>() / n;
    let mut num = 0.0;
    let mut den = 0.0;
    for &(t, l) in &pts {
        num += (t - mean_t) * (l - mean_ln);
        den += (t - mean_t).powi(2);
    }
    if den == 0.0 {
        return None;
    }
    Some(num / den)
}
