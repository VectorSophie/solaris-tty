//! Body orientation: deterministic, from `orientation model + scenario epoch
//! + world.time` only (see docs/phase2-research.md for sourcing).
//!
//! Two coordinate frames are in play. IAU/NAIF pole right-ascension and
//! declination are defined in the ICRF **equatorial** frame; this
//! simulation's world coordinates are an **ecliptic** frame (Z = ecliptic
//! north, matching `render::scale`'s sim->render mapping). Going from one to
//! the other requires an explicit rotation by Earth's J2000 obliquity — never
//! plug an equatorial pole RA/Dec straight into an ecliptic-frame vector.
//!
//! Chain for an IAU-sourced body: `body_fixed = R3(W) · R1(90°-δ0) ·
//! R3(90°+α0) · R1(-ε) · ecliptic_vector`, where ε is J2000 obliquity. A body
//! without published pole data instead gets its pole expressed directly in
//! the ecliptic frame (no R1(-ε) step) from its axial tilt — see
//! [`ApproximateObliquity`].

use glam::{Mat3, Vec3};

/// J2000.0 mean obliquity of the ecliptic (IAU value), degrees.
pub const OBLIQUITY_J2000_DEG: f64 = 23.439_291_1;

/// Which frame `pole_ra_deg`/`pole_dec_deg` are expressed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PoleFrame {
    /// ICRF equatorial (the frame IAU/NAIF pole elements are published in).
    IcrfEquatorial,
    /// This simulation's ecliptic frame directly (no obliquity step needed).
    EclipticJ2000,
}

/// A body's rotational state: IAU/NAIF-style pole + prime-meridian model,
/// evaluated at a given Julian Date.
#[derive(Clone, Copy, Debug)]
pub struct UniformOrientation {
    pub pole_ra_deg: f64,
    pub pole_dec_deg: f64,
    /// Prime-meridian angle at `epoch_jd`, degrees.
    pub prime_meridian_deg: f64,
    /// Rotation rate, degrees per day (positive = prograde).
    pub rotation_rate_deg_per_day: f64,
    pub epoch_jd: f64,
    frame: PoleFrame,
}

impl UniformOrientation {
    /// Build from published IAU/NAIF pole RA/Dec/W0/rate (ICRF equatorial).
    pub const fn iau(
        pole_ra_deg: f64,
        pole_dec_deg: f64,
        prime_meridian_deg: f64,
        rotation_rate_deg_per_day: f64,
        epoch_jd: f64,
    ) -> Self {
        Self {
            pole_ra_deg,
            pole_dec_deg,
            prime_meridian_deg,
            rotation_rate_deg_per_day,
            epoch_jd,
            frame: PoleFrame::IcrfEquatorial,
        }
    }

    /// Julian Date for a scenario epoch plus elapsed simulation seconds.
    /// `world.time` is elapsed sim seconds; this is the one place that
    /// crosses the seconds -> days -> Julian Date boundary.
    pub fn julian_date(epoch_jd: f64, world_time_seconds: f64) -> f64 {
        epoch_jd + world_time_seconds / 86_400.0
    }

    /// Ecliptic-frame -> body-fixed rotation matrix at Julian Date `jd`.
    pub fn rotation_matrix(&self, jd: f64) -> Mat3 {
        let elapsed_days = jd - self.epoch_jd;
        let w =
            (self.prime_meridian_deg + self.rotation_rate_deg_per_day * elapsed_days).to_radians();
        let dec = self.pole_dec_deg.to_radians();
        let ra = self.pole_ra_deg.to_radians();

        let (w_sin, w_cos) = (w.sin() as f32, w.cos() as f32);
        let r3_w = Mat3::from_cols_array(&[w_cos, w_sin, 0.0, -w_sin, w_cos, 0.0, 0.0, 0.0, 1.0]);

        let half_minus_dec = 90.0_f64.to_radians() - dec;
        let (dec_sin, dec_cos) = (half_minus_dec.sin() as f32, half_minus_dec.cos() as f32);
        let r1_dec =
            Mat3::from_cols_array(&[1.0, 0.0, 0.0, 0.0, dec_cos, dec_sin, 0.0, -dec_sin, dec_cos]);

        let half_plus_ra = 90.0_f64.to_radians() + ra;
        let (ra_sin, ra_cos) = (half_plus_ra.sin() as f32, half_plus_ra.cos() as f32);
        let r3_ra =
            Mat3::from_cols_array(&[ra_cos, ra_sin, 0.0, -ra_sin, ra_cos, 0.0, 0.0, 0.0, 1.0]);

        let pole_rotation = r3_w * r1_dec * r3_ra;
        match self.frame {
            PoleFrame::IcrfEquatorial => pole_rotation * ecliptic_to_equatorial(),
            PoleFrame::EclipticJ2000 => pole_rotation,
        }
    }

    /// Body-fixed direction for an ecliptic-frame direction vector at `jd`.
    pub fn body_fixed_direction(&self, jd: f64, ecliptic_dir: Vec3) -> Vec3 {
        self.rotation_matrix(jd) * ecliptic_dir
    }

    /// Planetographic (latitude, longitude) in degrees for a body-fixed unit
    /// direction. Body-fixed Z is the spin axis (north pole); longitude is
    /// measured east from the prime meridian in the body's equatorial plane.
    pub fn lat_lon_deg(body_fixed_dir: Vec3) -> (f64, f64) {
        let d = body_fixed_dir.normalize();
        let lat = (d.z as f64).asin().to_degrees();
        let mut lon = (d.y as f64).atan2(d.x as f64).to_degrees();
        if lon < 0.0 {
            lon += 360.0;
        }
        (lat, lon)
    }
}

/// R1(-ε): rotates this simulation's ecliptic-frame vector into the ICRF
/// equatorial frame IAU pole elements are defined in.
fn ecliptic_to_equatorial() -> Mat3 {
    let eps = -OBLIQUITY_J2000_DEG.to_radians();
    let (s, c) = (eps.sin() as f32, eps.cos() as f32);
    Mat3::from_cols_array(&[1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c])
}

/// IAU WGCCRE 2009 report (Archinal et al. 2011), Table 1. Pole precession
/// (T-linear terms) is dropped as negligible at terminal render resolution.
pub const EARTH_ORIENTATION: UniformOrientation =
    UniformOrientation::iau(0.0, 90.0, 190.147, 360.985_623_5, 2_451_545.0);

/// System III (magnetic-field/interior) rotation — the IAU-recommended
/// body-fixed frame — not the faster System I/II atmospheric rates.
pub const JUPITER_ORIENTATION: UniformOrientation =
    UniformOrientation::iau(268.057, 64.495, 284.95, 870.536, 2_451_545.0);

/// Deterministic fallback for bodies without published IAU pole data: the
/// pole is placed directly in this simulation's ecliptic frame, tilted from
/// ecliptic north by the body's own `axial_tilt` — never another body's
/// pole. Stylized (no real reference longitude), but at least derived from
/// the body's own declared numbers instead of invented ones.
#[derive(Debug, Clone, Copy)]
pub struct ApproximateObliquity {
    pub axial_tilt_deg: f64,
    /// Sidereal rotation period, hours. Negative = retrograde.
    pub rotation_hours: f64,
}

impl ApproximateObliquity {
    pub fn new(axial_tilt_deg: f64, rotation_hours: f64) -> Self {
        Self {
            axial_tilt_deg,
            rotation_hours,
        }
    }

    pub fn to_uniform_orientation(&self, epoch_jd: f64) -> UniformOrientation {
        // deg/day = 360° / (rotation_hours / 24 h/day); sign follows
        // rotation_hours so retrograde bodies rotate the correct way.
        let rotation_rate_deg_per_day = 360.0 / (self.rotation_hours / 24.0);
        UniformOrientation {
            pole_ra_deg: 0.0,
            pole_dec_deg: 90.0 - self.axial_tilt_deg,
            prime_meridian_deg: 0.0,
            rotation_rate_deg_per_day,
            epoch_jd,
            frame: PoleFrame::EclipticJ2000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_rotation_returns_to_identity_orientation() {
        let o = UniformOrientation::iau(0.0, 90.0, 0.0, 360.0, 0.0);
        let day0 = o.rotation_matrix(0.0);
        let day1 = o.rotation_matrix(1.0); // exactly one full rotation later
        assert!((day0.x_axis - day1.x_axis).length() < 1e-9);
        assert!((day0.y_axis - day1.y_axis).length() < 1e-9);
    }

    #[test]
    fn half_rotation_is_180_degrees() {
        let o = UniformOrientation::iau(0.0, 90.0, 0.0, 360.0, 0.0);
        let start = o.body_fixed_direction(0.0, Vec3::X);
        let half = o.body_fixed_direction(0.5, Vec3::X);
        assert!(
            (start.dot(half) - (-1.0)).abs() < 1e-6,
            "dot={}",
            start.dot(half)
        );
    }

    #[test]
    fn retrograde_sign_reverses_rotation_direction() {
        let prograde = UniformOrientation::iau(0.0, 90.0, 0.0, 360.0, 0.0);
        let retrograde = UniformOrientation::iau(0.0, 90.0, 0.0, -360.0, 0.0);
        let p = prograde.body_fixed_direction(0.1, Vec3::X);
        let r = retrograde.body_fixed_direction(0.1, Vec3::X);
        // Same axis, opposite sense: x-components should be opposite signs.
        assert!(p.x * r.x < 0.0, "p={p:?} r={r:?}");
    }

    #[test]
    fn rewind_is_deterministic() {
        let o = JUPITER_ORIENTATION;
        let a = o.rotation_matrix(2_460_000.123);
        let b = o.rotation_matrix(2_460_000.123);
        assert_eq!(a.to_cols_array(), b.to_cols_array());
    }

    #[test]
    fn spin_pole_direction_is_invariant_under_rotation() {
        let o = JUPITER_ORIENTATION;
        // The pole direction (body-fixed Z, mapped back to ecliptic) must be
        // the same at every time -- only the meridian sweeps.
        let z_axis = |jd: f64| o.rotation_matrix(jd).transpose() * Vec3::Z;
        let a = z_axis(2_451_545.0);
        let b = z_axis(2_451_600.0);
        assert!((a - b).length() < 1e-6, "pole drifted: {a:?} vs {b:?}");
    }

    #[test]
    fn ecliptic_to_equatorial_matches_known_obliquity_tilt() {
        // Ecliptic north (Z) tilts away from equatorial north by exactly ε.
        let z = ecliptic_to_equatorial() * Vec3::Z;
        let angle = z.dot(Vec3::Z).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(
            (angle - OBLIQUITY_J2000_DEG as f32).abs() < 0.01,
            "angle={angle}"
        );
    }

    #[test]
    fn body_fixed_round_trips_through_inertial() {
        let o = EARTH_ORIENTATION;
        let jd = 2_451_600.25;
        let v = Vec3::new(0.3, 0.7, 0.1).normalize();
        let body = o.body_fixed_direction(jd, v);
        let back = o.rotation_matrix(jd).transpose() * body;
        assert!((v - back).length() < 1e-6);
    }

    #[test]
    fn approximate_orientation_uses_the_bodys_own_tilt_not_jupiters() {
        let mars = ApproximateObliquity::new(25.19, 24.62).to_uniform_orientation(2_451_545.0);
        let saturn = ApproximateObliquity::new(26.73, 10.66).to_uniform_orientation(2_451_545.0);
        assert_eq!(mars.pole_dec_deg, 90.0 - 25.19);
        assert_eq!(saturn.pole_dec_deg, 90.0 - 26.73);
        // Two different bodies must get two different poles, not a shared
        // borrowed one -- the exact bug the dead code had.
        assert_ne!(mars.pole_dec_deg, saturn.pole_dec_deg);
        assert_ne!(mars.pole_ra_deg, JUPITER_ORIENTATION.pole_ra_deg);
    }

    #[test]
    fn approximate_orientation_rate_has_correct_units_and_sign() {
        // Earth-like: 23.93h prograde -> ~360 deg/day, not deg/second.
        let fast = ApproximateObliquity::new(23.44, 23.93).to_uniform_orientation(0.0);
        assert!(
            (fast.rotation_rate_deg_per_day - 361.5).abs() < 2.0,
            "rate={}",
            fast.rotation_rate_deg_per_day
        );
        // Retrograde (negative rotation_hours) must yield a negative rate.
        let venus = ApproximateObliquity::new(177.36, -5832.5).to_uniform_orientation(0.0);
        assert!(venus.rotation_rate_deg_per_day < 0.0);
    }

    #[test]
    fn lat_lon_recovers_pole_and_equator() {
        let (lat, _) = UniformOrientation::lat_lon_deg(Vec3::Z);
        assert!((lat - 90.0).abs() < 1e-4);
        let (lat_eq, lon_eq) = UniformOrientation::lat_lon_deg(Vec3::X);
        assert!(lat_eq.abs() < 1e-4);
        assert!(lon_eq.abs() < 1e-4);
    }
}
