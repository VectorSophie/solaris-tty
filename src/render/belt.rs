//! Stylized main asteroid belt: a fixed, deterministic set of particles with
//! real orbital elements, propagated analytically via [`crate::sim::kepler`]
//! at render time. Never touches the O(n^2) gravity solver — these are
//! decoration, not `World::bodies`. See docs/phase2-research-belt.md for the
//! sourcing behind every constant here (Kirkwood gaps, distributions).

use crate::sim::kepler::state_from_elements;
use crate::sim::units::AU;

/// Semi-major-axis span of the stylized belt, metres.
const INNER_EDGE_AU: f64 = 2.1;
const OUTER_EDGE_AU: f64 = 3.3;
const EDGE_TAPER_AU: f64 = 0.08;

/// Kirkwood gaps worth carving: (centre AU, half-width AU, depth 0..1).
/// The four strong ones (3:1, 5:2, 7:3, 2:1) plus a faint 4:1 notch.
const GAPS: [(f64, f64, f64); 5] = [
    (2.065, 0.018, 0.5),  // 4:1
    (2.502, 0.018, 0.9),  // 3:1
    (2.825, 0.018, 0.9),  // 5:2
    (2.958, 0.018, 0.85), // 7:3
    (3.279, 0.018, 0.9),  // 2:1
];

const ECCENTRICITY_SIGMA: f64 = 0.13;
const ECCENTRICITY_MAX: f64 = 0.35;
const INCLINATION_SIGMA_DEG: f64 = 9.0;
const INCLINATION_MAX_DEG: f64 = 30.0;

/// One belt particle's fixed orbital elements (radians, metres).
#[derive(Clone, Copy)]
pub struct Particle {
    a: f64,
    e: f64,
    incl: f64,
    node: f64,
    peri: f64,
    mean0: f64,
}

/// A tiny deterministic PRNG (SplitMix64) -- no `rand` dependency, always
/// the same seed so the belt looks identical every run.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn edge_taper(a_au: f64) -> f64 {
    let smoothstep = |t: f64| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let up = smoothstep((a_au - INNER_EDGE_AU) / EDGE_TAPER_AU);
    let down = smoothstep((OUTER_EDGE_AU - a_au) / EDGE_TAPER_AU);
    up.min(down)
}

fn gap_notch(a_au: f64) -> f64 {
    GAPS.iter().fold(1.0, |acc, &(centre, width, depth)| {
        acc * (1.0 - depth * (-((a_au - centre) / width).powi(2)).exp())
    })
}

/// Rayleigh-distributed draw with scale `sigma`, via inverse-CDF from one
/// uniform sample.
fn rayleigh(rng: &mut Rng, sigma: f64) -> f64 {
    let u = rng.next_f64().max(1e-12); // avoid ln(0)
    sigma * (-2.0 * u.ln()).sqrt()
}

/// Generate `count` particles, deterministically from `seed` (never system
/// time/entropy -- the same seed must always produce the same belt).
pub fn generate(count: usize, seed: u64) -> Vec<Particle> {
    let mut rng = Rng(seed);
    let mut particles = Vec::with_capacity(count);
    while particles.len() < count {
        let mut accepted_a_au = None;
        for _ in 0..50 {
            let candidate = INNER_EDGE_AU + rng.next_f64() * (OUTER_EDGE_AU - INNER_EDGE_AU);
            let weight = edge_taper(candidate) * gap_notch(candidate);
            if rng.next_f64() < weight {
                accepted_a_au = Some(candidate);
                break;
            }
        }
        let a_au = accepted_a_au
            .unwrap_or_else(|| INNER_EDGE_AU + rng.next_f64() * (OUTER_EDGE_AU - INNER_EDGE_AU));

        let e = rayleigh(&mut rng, ECCENTRICITY_SIGMA).min(ECCENTRICITY_MAX);
        let incl_deg = rayleigh(&mut rng, INCLINATION_SIGMA_DEG).min(INCLINATION_MAX_DEG);
        let node = rng.next_f64() * std::f64::consts::TAU;
        let peri = rng.next_f64() * std::f64::consts::TAU;
        let mean0 = rng.next_f64() * std::f64::consts::TAU;

        particles.push(Particle {
            a: a_au * AU,
            e,
            incl: incl_deg.to_radians(),
            node,
            peri,
            mean0,
        });
    }
    particles
}

/// Current heliocentric position of one particle at elapsed sim time
/// `time_seconds` (matching `World.time`'s convention: seconds since the
/// scenario epoch, mean anomaly 0 at that epoch), about a Sun of
/// gravitational parameter `mu`.
pub fn position_at(p: &Particle, mu: f64, time_seconds: f64) -> [f64; 3] {
    let n = (mu / (p.a * p.a * p.a)).sqrt(); // mean motion, rad/s
    let mean = p.mean0 + n * time_seconds;
    let (pos, _vel) = state_from_elements(mu, p.a, p.e, p.incl, p.node, p.peri, mean);
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_is_deterministic_for_the_same_seed() {
        let a = generate(100, 42);
        let b = generate(100, 42);
        for (pa, pb) in a.iter().zip(b.iter()) {
            assert_eq!(pa.a, pb.a);
            assert_eq!(pa.e, pb.e);
            assert_eq!(pa.mean0, pb.mean0);
        }
    }

    #[test]
    fn different_seeds_give_different_belts() {
        let a = generate(50, 1);
        let b = generate(50, 2);
        assert!(a.iter().zip(b.iter()).any(|(pa, pb)| pa.a != pb.a));
    }

    #[test]
    fn all_particles_stay_within_the_belt_span() {
        let particles = generate(300, 7);
        for p in &particles {
            let a_au = p.a / AU;
            assert!(
                (INNER_EDGE_AU..=OUTER_EDGE_AU).contains(&a_au),
                "a = {a_au} AU out of range"
            );
            assert!(p.e < ECCENTRICITY_MAX + 1e-9);
            assert!(p.incl.to_degrees() < INCLINATION_MAX_DEG + 1e-9);
        }
    }

    #[test]
    fn strong_kirkwood_gaps_are_visibly_thinner_than_neighboring_bins() {
        // With gaps carved in, a large sample should show markedly fewer
        // particles landing exactly at a strong gap centre than just
        // outside it.
        let particles = generate(4000, 99);
        let bin_width = 0.01;
        let count_near = |centre: f64| {
            particles
                .iter()
                .filter(|p| ((p.a / AU) - centre).abs() < bin_width)
                .count()
        };
        for &(centre, _, depth) in GAPS.iter().filter(|&&(_, _, d)| d > 0.8) {
            let at_gap = count_near(centre);
            let beside_gap = count_near(centre + 0.06).max(count_near(centre - 0.06));
            assert!(
                (at_gap as f64) < (beside_gap as f64) * (1.0 - depth * 0.5),
                "gap at {centre} AU not thinned: at={at_gap} beside={beside_gap}"
            );
        }
    }

    #[test]
    fn position_at_matches_kepler_period() {
        let particles = generate(1, 3);
        let p = particles[0];
        let mu = 1.327_124_4e20; // heliocentric GM, m^3/s^2
        let period = std::f64::consts::TAU / (mu / (p.a * p.a * p.a)).sqrt();
        let start = position_at(&p, mu, 0.0);
        let after_one_period = position_at(&p, mu, period);
        let dist = ((start[0] - after_one_period[0]).powi(2)
            + (start[1] - after_one_period[1]).powi(2)
            + (start[2] - after_one_period[2]).powi(2))
        .sqrt();
        assert!(
            dist < 1.0,
            "should return to the same point after one period: {dist} m off"
        );
    }
}
