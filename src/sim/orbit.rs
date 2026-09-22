//! Two-body orbital elements relative to a dominant attractor. Drives the
//! trace panel's classification and the escape/orbit checks.

use super::body::{vec_cross, vec_dot, vec_len, vec_sub, Body};

/// Orbit classification from specific orbital energy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Bound,      // ε < 0  (ellipse; near-circular when e ~ 0)
    Parabolic,  // ε ~ 0  (e ~ 1)
    Hyperbolic, // ε > 0  (unbound escape)
}

/// Elements of `body` relative to attractor mass `m_attractor` at position
/// `attractor_pos` / velocity `attractor_vel`. `mu = G * m_attractor`.
#[derive(Debug, Clone, Copy)]
pub struct Elements {
    pub mu: f64,
    pub r: f64,               // separation, m
    pub speed: f64,           // relative speed, m/s
    pub v_circular: f64,      // √(mu/r)
    pub v_escape: f64,        // √(2mu/r)
    pub specific_energy: f64, // ε = v²/2 − mu/r
    pub eccentricity: f64,
    pub semi_major_axis: f64, // −mu/(2ε); +inf-ish for ε→0, negative for hyperbolic
    pub inclination: f64,     // radians, relative to the sim XY (ecliptic) plane
    /// Longitude of periapsis in the sim XY plane, radians (direction of
    /// the eccentricity vector). Meaningless (0.0) for a circular orbit.
    pub periapsis_longitude: f64,
    pub class: Class,
}

pub fn elements(
    body: &Body,
    attractor_pos: [f64; 3],
    attractor_vel: [f64; 3],
    mu: f64,
) -> Elements {
    let r_vec = vec_sub(body.pos, attractor_pos);
    let v_vec = vec_sub(body.vel, attractor_vel);
    let r = vec_len(r_vec);
    let v = vec_len(v_vec);

    let v_circular = (mu / r).sqrt();
    let v_escape = (2.0 * mu / r).sqrt();
    let specific_energy = v * v / 2.0 - mu / r;

    // Eccentricity vector: e = ((v² − mu/r) r − (r·v) v) / mu
    let rv = vec_dot(r_vec, v_vec);
    let c1 = v * v - mu / r;
    let mut e_vec = [0.0; 3];
    for k in 0..3 {
        e_vec[k] = (c1 * r_vec[k] - rv * v_vec[k]) / mu;
    }
    let eccentricity = vec_len(e_vec);
    let periapsis_longitude = e_vec[1].atan2(e_vec[0]);

    let semi_major_axis = if specific_energy != 0.0 {
        -mu / (2.0 * specific_energy)
    } else {
        f64::INFINITY
    };

    // Inclination from the specific angular momentum h = r × v.
    let h = vec_cross(r_vec, v_vec);
    let h_len = vec_len(h);
    let inclination = if h_len > 0.0 {
        (h[2] / h_len).clamp(-1.0, 1.0).acos()
    } else {
        0.0
    };

    // Small band around zero counts as parabolic (numerically ε is never exact).
    let class = if specific_energy < -1e-6 * (mu / r) {
        Class::Bound
    } else if specific_energy > 1e-6 * (mu / r) {
        Class::Hyperbolic
    } else {
        Class::Parabolic
    };

    Elements {
        mu,
        r,
        speed: v,
        v_circular,
        v_escape,
        specific_energy,
        eccentricity,
        semi_major_axis,
        inclination,
        periapsis_longitude,
        class,
    }
}

/// Hill-sphere radius: the distance from a body (mass `m`, orbiting an
/// attractor of mass `m_attractor` with semi-major axis `a` and eccentricity
/// `e`) within which its own gravity dominates -- e.g. the region a moon
/// must stay inside to remain bound to its planet rather than the Sun.
/// Uses the pericenter-distance form `a(1-e)`, stricter than the common
/// circular-orbit approximation that drops the `(1-e)` factor.
pub fn hill_radius(a: f64, e: f64, m: f64, m_attractor: f64) -> f64 {
    a * (1.0 - e) * (m / (3.0 * m_attractor)).cbrt()
}

/// Greatest common divisor, for reducing a resonance ratio to lowest terms.
fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Detect a mean-motion resonance between two orbital periods (seconds):
/// the smallest-denominator `(p, q)` with `q/p` within `tolerance` (relative)
/// of `period_outer / period_inner`, searching `p, q` up to `max_int`.
/// `None` if no ratio that small matches within tolerance.
pub fn resonance(
    period_inner: f64,
    period_outer: f64,
    tolerance: f64,
    max_int: u32,
) -> Option<(u32, u32)> {
    let ratio = period_outer / period_inner;
    let mut best: Option<(u32, u32, f64)> = None;
    for q in 1..=max_int {
        for p in 1..=max_int {
            if gcd(p, q) != 1 {
                continue;
            }
            let candidate = q as f64 / p as f64;
            let err = (candidate - ratio).abs() / ratio;
            if err < tolerance && best.is_none_or(|(_, _, best_err)| err < best_err) {
                best = Some((p, q, err));
            }
        }
    }
    best.map(|(p, q, _)| (p, q))
}

impl Elements {
    /// Orbital period, s (only meaningful for bound orbits).
    pub fn period(&self) -> Option<f64> {
        if self.class == Class::Bound && self.semi_major_axis > 0.0 {
            Some(2.0 * std::f64::consts::PI * (self.semi_major_axis.powi(3) / self.mu).sqrt())
        } else {
            None
        }
    }

    /// First-order GR perihelion advance in arcseconds per century, for a bound
    /// orbit: Δϖ = 6π·μ / (c²·a·(1−e²)) radians per orbit, scaled by the number
    /// of orbits in a century. None for unbound orbits.
    pub fn gr_precession_arcsec_per_century(&self, c: f64) -> Option<f64> {
        let period = self.period()?;
        let a = self.semi_major_axis;
        let denom = c * c * a * (1.0 - self.eccentricity * self.eccentricity);
        let per_orbit = 6.0 * std::f64::consts::PI * self.mu / denom; // radians
        let orbits_per_century = (100.0 * 365.25 * 86_400.0) / period;
        let rad_to_arcsec = 180.0 / std::f64::consts::PI * 3600.0;
        Some(per_orbit * orbits_per_century * rad_to_arcsec)
    }

    /// Human-readable status line for the trace panel.
    pub fn status(&self) -> &'static str {
        match self.class {
            Class::Hyperbolic => "unbound — hyperbolic escape trajectory",
            Class::Parabolic => "marginal — near parabolic escape",
            Class::Bound => {
                if self.eccentricity < 0.05 {
                    "bound — near-circular orbit"
                } else if self.eccentricity < 0.6 {
                    "bound — elliptical orbit"
                } else {
                    "bound — highly eccentric orbit"
                }
            }
        }
    }
}
