//! Circular Restricted Three-Body Problem: a massless test particle under
//! two massive bodies that orbit their barycentre in a perfect circle.
//!
//! This is a genuinely separate, self-contained analytical tool -- not an
//! extension of the general N-body integrator. Units are normalized:
//! separation = 1, total mass = 1, angular velocity of the primaries = 1.
//! Works in the frame **co-rotating** with the two primaries, so they sit
//! fixed at `(-mu, 0)` (primary, mass `1-mu`) and `(1-mu, 0)` (secondary,
//! mass `mu`).
//!
//! Convention (documented explicitly, since sources disagree on sign/scale):
//! effective potential `Omega(x,y) = (x^2+y^2)/2 + (1-mu)/r1 + mu/r2`, Jacobi
//! constant `C_J = 2*Omega - (vx^2+vy^2)`. A point is dynamically accessible
//! for a given `C_J` exactly where `2*Omega(x,y) >= C_J` (kinetic energy
//! would be non-negative there).
//!
//! See docs/phase2-research-advanced-science.md, item 3, for sourcing.

/// A CR3BP system: just the normalized mass ratio `mu = m2/(m1+m2)`.
#[derive(Clone, Copy, Debug)]
pub struct Cr3bp {
    pub mu: f64,
}

impl Cr3bp {
    pub fn new(mu: f64) -> Self {
        Self { mu }
    }

    /// Sun-Earth system (Earth+Moon mass folded into the secondary, the
    /// usual convention since the CR3BP treats the pair as one body).
    pub fn sun_earth() -> Self {
        Self::new(3.003_e-6)
    }

    /// Earth-Moon system.
    pub fn earth_moon() -> Self {
        Self::new(0.012_15)
    }

    fn r1(&self, x: f64, y: f64) -> f64 {
        ((x + self.mu).powi(2) + y * y).sqrt()
    }

    fn r2(&self, x: f64, y: f64) -> f64 {
        ((x - 1.0 + self.mu).powi(2) + y * y).sqrt()
    }

    /// Effective (pseudo-)potential Omega(x,y), normalized units.
    pub fn effective_potential(&self, x: f64, y: f64) -> f64 {
        let r1 = self.r1(x, y);
        let r2 = self.r2(x, y);
        (x * x + y * y) / 2.0 + (1.0 - self.mu) / r1 + self.mu / r2
    }

    /// Jacobi constant for state `(x, y, vx, vy)`, normalized units.
    pub fn jacobi_constant(&self, x: f64, y: f64, vx: f64, vy: f64) -> f64 {
        2.0 * self.effective_potential(x, y) - (vx * vx + vy * vy)
    }

    /// True if a test particle with Jacobi constant `c_j` could ever reach
    /// `(x, y)` -- i.e. its kinetic energy there would be non-negative.
    pub fn is_accessible(&self, x: f64, y: f64, c_j: f64) -> bool {
        2.0 * self.effective_potential(x, y) >= c_j
    }

    /// x-derivative of Omega along y=0 (used by the L1/L2/L3 root-find);
    /// this is zero exactly at a collinear equilibrium point.
    fn domega_dx_on_axis(&self, x: f64) -> f64 {
        let h = 1e-6 * x.abs().max(1.0);
        (self.effective_potential(x + h, 0.0) - self.effective_potential(x - h, 0.0)) / (2.0 * h)
    }

    /// Newton's method (numerical derivative) starting from `x0`, for one
    /// collinear Lagrange point.
    fn solve_collinear(&self, mut x: f64) -> f64 {
        for _ in 0..100 {
            let f = self.domega_dx_on_axis(x);
            let h = 1e-6 * x.abs().max(1.0);
            let f_prime =
                (self.domega_dx_on_axis(x + h) - self.domega_dx_on_axis(x - h)) / (2.0 * h);
            if f_prime.abs() < 1e-300 {
                break;
            }
            let step = f / f_prime;
            x -= step;
            if step.abs() < 1e-14 {
                break;
            }
        }
        x
    }

    /// The five Lagrange points, normalized `(x, y)` coordinates, in the
    /// canonical order L1, L2, L3, L4, L5.
    pub fn lagrange_points(&self) -> [(f64, f64); 5] {
        let mu = self.mu;
        // Standard small-mu approximations as Newton starting points; Newton
        // converges to machine precision from these regardless of mu.
        let hill = (mu / 3.0).cbrt();
        let l1 = self.solve_collinear(1.0 - mu - hill);
        let l2 = self.solve_collinear(1.0 - mu + hill);
        let l3 = self.solve_collinear(-1.0 - (5.0 / 12.0) * mu);
        // L4/L5: exact closed form, equilateral triangle with the primaries.
        let l4 = (0.5 - mu, 3f64.sqrt() / 2.0);
        let l5 = (0.5 - mu, -3f64.sqrt() / 2.0);
        [(l1, 0.0), (l2, 0.0), (l3, 0.0), l4, l5]
    }

    /// Jacobi constant at each of the five Lagrange points (a stationary
    /// test particle there has zero velocity), in L1..L5 order.
    pub fn critical_jacobi_constants(&self) -> [f64; 5] {
        self.lagrange_points()
            .map(|(x, y)| self.jacobi_constant(x, y, 0.0, 0.0))
    }

    /// Map a normalized CR3BP `(x, y)` to real distance units for a pair
    /// separated by `separation` (metres), with the secondary currently at
    /// angle `phase` (radians) from the simulation's +X axis in the
    /// ecliptic plane -- i.e. this un-rotates the co-rotating frame back to
    /// the instantaneous inertial frame at that moment. Returns a 3D
    /// position (z=0: CR3BP is planar).
    pub fn to_real_position(&self, x: f64, y: f64, separation: f64, phase: f64) -> [f64; 3] {
        let (s, c) = phase.sin_cos();
        [
            (x * c - y * s) * separation,
            (x * s + y * c) * separation,
            0.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l4_and_l5_form_equilateral_triangles_with_the_primaries() {
        let sys = Cr3bp::sun_earth();
        let [_, _, _, l4, l5] = sys.lagrange_points();
        for (x, y) in [l4, l5] {
            let r1 = sys.r1(x, y);
            let r2 = sys.r2(x, y);
            assert!((r1 - 1.0).abs() < 1e-9, "r1={r1}");
            assert!((r2 - 1.0).abs() < 1e-9, "r2={r2}");
        }
    }

    #[test]
    fn collinear_points_are_genuine_equilibria() {
        let sys = Cr3bp::sun_earth();
        let [l1, l2, l3, _, _] = sys.lagrange_points();
        for (x, y) in [l1, l2, l3] {
            assert_eq!(y, 0.0);
            let grad = sys.domega_dx_on_axis(x);
            assert!(grad.abs() < 1e-9, "not an equilibrium: x={x} grad={grad}");
        }
    }

    #[test]
    fn collinear_points_fall_in_the_expected_regions() {
        let sys = Cr3bp::sun_earth();
        let [(l1, _), (l2, _), (l3, _), _, _] = sys.lagrange_points();
        // L1 sits between the primaries, close to the secondary (x=1-mu).
        assert!(l1 > 0.98 && l1 < 1.0 - sys.mu, "L1={l1}");
        // L2 sits just beyond the secondary.
        assert!(l2 > 1.0 - sys.mu && l2 < 1.02, "L2={l2}");
        // L3 sits on the far side of the primary, just past x=-1.
        assert!(l3 < -0.99 && l3 > -1.01, "L3={l3}");
    }

    #[test]
    fn critical_jacobi_constants_follow_the_known_ordering() {
        // Textbook result: C_J(L1) > C_J(L2) > C_J(L3) > C_J(L4) = C_J(L5).
        let sys = Cr3bp::sun_earth();
        let [c1, c2, c3, c4, c5] = sys.critical_jacobi_constants();
        assert!(c1 > c2, "C1={c1} C2={c2}");
        assert!(c2 > c3, "C2={c2} C3={c3}");
        assert!(c3 > c4, "C3={c3} C4={c4}");
        assert!((c4 - c5).abs() < 1e-9, "C4={c4} C5={c5}");
    }

    #[test]
    fn accessibility_matches_the_jacobi_constant_definition() {
        let sys = Cr3bp::sun_earth();
        // Right next to the secondary, the potential diverges, so any
        // finite C_J leaves that point accessible.
        let very_close_to_secondary = 1.0 - sys.mu + 1e-12;
        assert!(sys.is_accessible(very_close_to_secondary, 0.0, 1000.0));
        // A C_J far above every critical value forbids essentially
        // everywhere except right at the primaries.
        assert!(!sys.is_accessible(0.5, 0.5, 100.0));
    }

    #[test]
    fn to_real_position_preserves_distance_from_origin() {
        let sys = Cr3bp::sun_earth();
        let separation = 1.496e11;
        let (x, y): (f64, f64) = (0.5, 0.3);
        let r_norm = (x * x + y * y).sqrt();
        for phase in [0.0, 1.0, std::f64::consts::PI, 4.0] {
            let p = sys.to_real_position(x, y, separation, phase);
            let r_real = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            assert!((r_real - r_norm * separation).abs() / (r_norm * separation) < 1e-9);
        }
    }
}
