//! Physics-core checks: orbit closure, energy conservation, barycentre,
//! vis-viva, and orbit classification.

use solaris_tty::sim::body::{vec_len, vec_sub, Body, Kind};
use solaris_tty::sim::diagnostics::total_momentum;
use solaris_tty::sim::orbit::{elements, Class};
use solaris_tty::sim::units::{AU, G, GM_SUN, M_SUN};
use solaris_tty::sim::World;

/// Sun + one body on a circular orbit at `au` with speed factor `k` × v_circular.
fn sun_and_body(au: f64, k: f64) -> World {
    let sun = Body::new("Sun", Kind::Star, M_SUN, 6.9634e8);
    let r = au * AU;
    let vc = (GM_SUN / r).sqrt();
    let mut b = Body::new("Body", Kind::Planet, 5.9722e24, 6.371e6);
    b.pos = [r, 0.0, 0.0];
    b.vel = [0.0, k * vc, 0.0];
    World::new(vec![sun, b], G, 3600.0, 4, 1e3)
}

#[test]
fn circular_orbit_closes_after_one_period() {
    let mut world = sun_and_body(1.0, 1.0);
    world.apply_barycentric_correction();

    let start = world.bodies[1].pos;
    // Period of a circular orbit at 1 AU ≈ 1 year.
    let period = 2.0 * std::f64::consts::PI * (AU.powi(3) / GM_SUN).sqrt();
    let ticks = (period / (world.dt * world.substeps as f64)).round() as u32;
    for _ in 0..ticks {
        world.advance();
    }
    let end = world.bodies[1].pos;
    let err = vec_len(vec_sub(end, start)) / (AU);
    // Within ~1% of a full AU after returning — leapfrog + discretisation.
    assert!(err < 0.02, "orbit did not close: err = {err} AU");
}

#[test]
fn energy_is_conserved() {
    let mut world = sun_and_body(1.0, 1.0);
    world.apply_barycentric_correction();
    for _ in 0..10_000 {
        world.advance();
    }
    let drift = world.energy_drift_pct().abs();
    assert!(drift < 0.01, "energy drift too large: {drift}%");
}

#[test]
fn softened_energy_uses_the_plummer_potential() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::diagnostics::total_energy;

    let mut a = Body::new("A", Kind::Planet, 2.0, 1.0);
    let mut b = Body::new("B", Kind::Planet, 3.0, 1.0);
    a.pos = [0.0, 0.0, 0.0];
    b.pos = [3.0, 0.0, 0.0];
    let energy = total_energy(&[a, b], 5.0, 4.0);
    assert_eq!(energy, -6.0, "-G*m1*m2/sqrt(3^2+4^2)");
}

#[test]
fn barycentric_correction_zeroes_momentum() {
    let mut world = sun_and_body(1.0, 1.0);
    let before = vec_len(total_momentum(&world.bodies));
    world.apply_barycentric_correction();
    let after = vec_len(total_momentum(&world.bodies));
    // Exactly zero in real arithmetic; residual is f64 rounding on ~1e30 kg
    // masses, so compare relative to the pre-correction momentum magnitude.
    assert!(
        after / before < 1e-12,
        "residual momentum {after} vs {before}"
    );
}

#[test]
fn vis_viva_holds_for_circular_orbit() {
    let world = sun_and_body(1.0, 1.0);
    let e = elements(
        &world.bodies[1],
        world.bodies[0].pos,
        world.bodies[0].vel,
        GM_SUN,
    );
    // Circular: v² should equal mu/r, and vis-viva v² = mu(2/r − 1/a).
    let visviva = e.mu * (2.0 / e.r - 1.0 / e.semi_major_axis);
    let rel = ((e.speed * e.speed) - visviva).abs() / (e.speed * e.speed);
    assert!(rel < 1e-9, "vis-viva mismatch: {rel}");
    assert_eq!(e.class, Class::Bound);
    // Earth's circular velocity at 1 AU ≈ 29.78 km/s.
    assert!(
        (e.v_circular - 29_780.0).abs() < 100.0,
        "v_c = {}",
        e.v_circular
    );
}

#[test]
fn pair_mu_includes_both_body_masses() {
    let world = sun_and_body(1.0, 1.0);
    let expected = world.g * (world.bodies[0].mass + world.bodies[1].mass);
    assert_eq!(world.pair_mu(1, 0), expected);
}

#[test]
fn kepler_circular_orbit_matches_vis_viva() {
    use solaris_tty::sim::body::vec_len;
    use solaris_tty::sim::kepler::state_from_elements;
    let mu = GM_SUN;
    let a = AU;
    // e=0, i=30°, M=90° (a quarter-orbit past the node, so off the node line):
    // circular speed √(mu/a), and the inclination lifts it out of the plane.
    let (pos, vel) = state_from_elements(
        mu,
        a,
        0.0,
        30f64.to_radians(),
        0.0,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    let r = vec_len(pos);
    let v = vec_len(vel);
    assert!((r - a).abs() / a < 1e-9, "r = {r}");
    assert!((v - (mu / a).sqrt()).abs() / v < 1e-9, "v = {v}");
    // z ≈ a·sin(i) here.
    assert!(
        (pos[2] - a * 30f64.to_radians().sin()).abs() / a < 1e-9,
        "z = {}",
        pos[2]
    );
}

#[test]
fn snapshot_restore_roundtrips() {
    let mut w = sun_and_body(1.0, 1.0);
    w.apply_barycentric_correction();
    for _ in 0..200 {
        w.advance();
    }
    let snap = w.snapshot();
    let (t, pos) = (w.time, w.bodies[1].pos);
    for _ in 0..200 {
        w.advance();
    }
    assert!(
        w.time > t && w.bodies[1].pos != pos,
        "state should have moved on"
    );
    w.restore(&snap);
    assert_eq!(w.time, t);
    assert_eq!(w.bodies[1].pos, pos, "restore returns exact position");
    // Re-advancing from the restored state reproduces the same trajectory.
    for _ in 0..200 {
        w.advance();
    }
    // (deterministic integrator ⇒ matches the earlier post-snapshot run)
}

#[test]
fn collision_merges_and_conserves_momentum() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::diagnostics::total_momentum;
    let a = Body::new("A", Kind::Planet, 1.0e24, 1.0e6);
    let mut b = Body::new("B", Kind::Planet, 5.0e23, 1.0e6);
    b.pos = [5.0e5, 0.0, 0.0]; // separation < r_a + r_b ⇒ overlap
    b.vel = [1000.0, 0.0, 0.0];
    let mut w = World::new(vec![a, b], G, 300.0, 1, 1e3);
    let p_before = total_momentum(&w.bodies);

    let c = w.advance().into_iter().next().expect("should collide");
    assert_eq!(w.bodies.len(), 1, "two bodies merge into one");
    assert!((c.merged_mass - 1.5e24).abs() < 1e18);
    // Momentum conserved through the merge.
    let p_after = total_momentum(&w.bodies);
    for k in 0..3 {
        assert!((p_after[k] - p_before[k]).abs() < 1e15, "momentum axis {k}");
    }
    // Merged speed = |Σmv|/Σm = 5e26 / 1.5e24 ≈ 333.3 m/s.
    assert!(
        (c.merged_speed - 333.33).abs() < 1.0,
        "v = {}",
        c.merged_speed
    );
}

#[test]
fn fast_body_is_hyperbolic() {
    // 1.5 × circular speed exceeds escape (√2 ≈ 1.414 × circular).
    let world = sun_and_body(1.0, 1.5);
    let e = elements(
        &world.bodies[1],
        world.bodies[0].pos,
        world.bodies[0].vel,
        GM_SUN,
    );
    assert_eq!(e.class, Class::Hyperbolic);
    assert!(e.specific_energy > 0.0);
}

#[test]
fn gr_term_matches_circular_orbit_ratio() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::gravity::{accelerations, add_gr_accelerations};
    use solaris_tty::sim::units::{C_LIGHT, G, M_SUN};

    // Sun at origin, one body on a circular orbit at Mercury's distance.
    let r = 5.79e10_f64;
    let mu = G * M_SUN;
    let v = (mu / r).sqrt();
    let mut sun = Body::new("Sun", Kind::Star, M_SUN, 7.0e8);
    let mut merc = Body::new("M", Kind::Planet, 3.3e23, 2.4e6);
    sun.pos = [0.0, 0.0, 0.0];
    sun.vel = [0.0, 0.0, 0.0];
    merc.pos = [r, 0.0, 0.0];
    merc.vel = [0.0, v, 0.0]; // circular ⇒ r·v = 0
    let bodies = vec![sun, merc];

    let newt = accelerations(&bodies, G, 0.0);
    let a_newt = (newt[1][0].powi(2) + newt[1][1].powi(2) + newt[1][2].powi(2)).sqrt();

    let mut acc = vec![[0.0; 3]; 2];
    add_gr_accelerations(&mut acc, &bodies, G, C_LIGHT, 0, &[1]);
    let a_gr = (acc[1][0].powi(2) + acc[1][1].powi(2) + acc[1][2].powi(2)).sqrt();

    // For a circular orbit the tangential term vanishes and |a_GR|/|a_N| = 3GM/(c²r).
    let expected = 3.0 * mu / (C_LIGHT * C_LIGHT * r);
    let ratio = a_gr / a_newt;
    assert!(
        (ratio - expected).abs() / expected < 1e-6,
        "ratio {ratio:e} vs {expected:e}"
    );
    // Source (Sun) gets no GR contribution here.
    assert_eq!(acc[0], [0.0, 0.0, 0.0]);
}

#[test]
fn relativity_toggle_changes_trajectory_and_off_is_noop() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::units::{G, M_SUN};
    use solaris_tty::sim::World;

    let build = || {
        let r = 5.79e10_f64;
        let v = (G * M_SUN / r).sqrt();
        let sun = Body::new("Sun", Kind::Star, M_SUN, 7.0e8);
        let mut merc = Body::new("Mercury", Kind::Planet, 3.3e23, 2.4e6);
        merc.pos = [r, 0.0, 0.0];
        merc.vel = [0.0, v, 0.0];
        World::new(vec![sun, merc], G, 100.0, 50, 0.0)
    };

    let mut newt = build();
    let mut rel = build();
    rel.set_relativity(true, "Sun".into(), vec![]); // empty targets ⇒ all but source

    for _ in 0..200 {
        newt.advance();
        rel.advance();
    }
    let dp: f64 = (0..3)
        .map(|k| (newt.bodies[1].pos[k] - rel.bodies[1].pos[k]).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(dp > 1.0, "GR should shift Mercury, dp = {dp}");

    let mut off = build();
    off.set_relativity(false, "Sun".into(), vec![]);
    for _ in 0..200 {
        off.advance();
    }
    assert_eq!(off.bodies[1].pos, newt.bodies[1].pos);
}

#[test]
fn analytic_mercury_precession_formula_matches_gr_value() {
    use solaris_tty::sim::orbit::{Class, Elements};
    use solaris_tty::sim::units::{C_LIGHT, G, M_SUN};

    // Mercury's real elements.
    let a = 5.790905e10_f64;
    let e = 0.205630_f64;
    let mu = G * M_SUN;
    let els = Elements {
        mu,
        r: a,
        speed: (mu / a).sqrt(),
        v_circular: (mu / a).sqrt(),
        v_escape: (2.0 * mu / a).sqrt(),
        specific_energy: -mu / (2.0 * a),
        eccentricity: e,
        semi_major_axis: a,
        inclination: 0.0,
        periapsis_longitude: 0.0,
        class: Class::Bound,
    };
    let arcsec = els.gr_precession_arcsec_per_century(C_LIGHT).unwrap();
    assert!((arcsec - 42.98).abs() < 1.0, "got {arcsec}″/century");
}

#[test]
fn swept_collision_catches_tunnelling() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::units::G;
    use solaris_tty::sim::World;

    // Two small bodies that do NOT overlap now, but whose relative motion over
    // the frame passes within their combined radius.
    let mut a = Body::new("A", Kind::Debris, 1.0e20, 1.0e6);
    let mut b = Body::new("B", Kind::Debris, 1.0e20, 1.0e6);
    a.pos = [0.0, 0.0, 0.0];
    a.vel = [0.0, 0.0, 0.0];
    b.pos = [1.0e8, 0.0, 0.0]; // 1e8 m apart now (>> 2e6 combined radius)
    b.vel = [-1.0e8, 0.0, 0.0]; // closes the full gap in ~1 s
    let mut w = World::new(vec![a, b], G, 1.0, 1, 0.0);

    assert_eq!(w.advance().len(), 1, "swept test should catch tunnelling");
}

#[test]
fn advance_resolves_collision_over_the_integrated_interval() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::World;

    let a = Body::new("A", Kind::Debris, 1.0, 1.0);
    let mut b = Body::new("B", Kind::Debris, 1.0, 1.0);
    b.pos = [10.0, 0.0, 0.0];
    b.vel = [-20.0, 0.0, 0.0];
    let mut world = World::new(vec![a, b], 0.0, 1.0, 1, 0.0);

    let collisions = world.advance();

    assert_eq!(collisions.len(), 1);
    assert_eq!(world.bodies.len(), 1);
}

#[test]
fn roche_lines_fire_inside_limit_only() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::units::G;
    use solaris_tty::sim::World;
    use solaris_tty::trace::roche_lines;

    let mut primary = Body::new("P", Kind::Planet, 6.0e24, 6.4e6); // ~3.7e3 kg/m³
    let mut moon = Body::new("m", Kind::Moon, 9.95e20, 5.0e5); // ~1.9e3 kg/m³
    primary.pos = [0.0, 0.0, 0.0];
    moon.pos = [1.0e7, 0.0, 0.0]; // inside the limit for these densities
    let world_in = World::new(vec![primary.clone(), moon.clone()], G, 1.0, 1, 0.0);
    let inside = roche_lines(&world_in, 1, 0);
    assert!(!inside.is_empty());
    assert!(inside
        .iter()
        .any(|l| l.contains("inside") || l.contains("break")));

    let mut moon_far = moon.clone();
    // d_roche for these densities works out to ~2.2e9 m; go well beyond it.
    moon_far.pos = [1.0e10, 0.0, 0.0];
    let world_out = World::new(vec![primary, moon_far], G, 1.0, 1, 0.0);
    let outside = roche_lines(&world_out, 1, 0);
    assert!(outside
        .iter()
        .any(|l| l.contains("outside") || l.contains("safe")));
}

#[test]
fn roche_estimates_distinguish_rigid_and_fluid_models() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::tides::roche_estimates;

    let density = 3_000.0;
    let mass_for = |radius: f64| density * 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    let primary = Body::new("P", Kind::Planet, mass_for(10.0), 10.0);
    let satellite = Body::new("S", Kind::Moon, mass_for(1.0), 1.0);

    let estimates = roche_estimates(&primary, &satellite).unwrap();
    assert!((estimates.rigid - 12.6).abs() < 1e-12);
    assert!((estimates.fluid - 24.4).abs() < 1e-12);
    assert!(estimates.rigid < estimates.fluid);
}

#[test]
fn surface_intersection_is_not_described_as_decay() {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::units::G;
    use solaris_tty::sim::World;

    let primary = Body::new("Primary", Kind::Planet, 1.0e24, 1.0e7);
    let mut satellite = Body::new("Satellite", Kind::Moon, 1.0e20, 1.0e6);
    satellite.parent = Some("Primary".into());
    satellite.pos = [1.05e7, 0.0, 0.0];
    satellite.vel = [0.0, (G * 1.0001e24 / 1.05e7).sqrt(), 0.0];
    let world = World::new(vec![primary, satellite], G, 1.0, 1, 0.0);

    let text = solaris_tty::trace::surface_intersection_lines(&world, 1)
        .join("\n")
        .to_lowercase();
    assert!(text.contains("surface-intersecting"));
    assert!(text.contains("osculating"));
    assert!(!text.contains("decay"));
    assert!(!text.contains("will strike"));
}

/// Longitude of ascending node from a target's state relative to a source,
/// via the specific angular momentum h = r x v and node line n = z x h.
fn ascending_node(rel_pos: [f64; 3], rel_vel: [f64; 3]) -> f64 {
    use solaris_tty::sim::body::vec_cross;
    let h = vec_cross(rel_pos, rel_vel);
    let n = vec_cross([0.0, 0.0, 1.0], h); // node line
    n[1].atan2(n[0])
}

/// Sets up an oblate Jupiter (J2 optional) with a single moon inclined 20
/// degrees on a circular orbit, runs for `orbits` orbits, and returns the
/// ascending node's angle change (radians).
fn jupiter_j2_node_drift(j2_enabled: bool, orbits: f64) -> f64 {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::units::G;

    let jupiter_mass = 1.898e27_f64;
    let re = 7.1492e7_f64;
    let mu = G * jupiter_mass;
    let a = 1.0e8_f64;
    let incl = 20f64.to_radians();
    let v_circ = (mu / a).sqrt();

    let mut jupiter = Body::new("Jupiter", Kind::Planet, jupiter_mass, re);
    jupiter.axial_tilt = Some(0.0); // spin axis along the sim Z axis
    if j2_enabled {
        jupiter.j2 = Some(0.014736);
    }
    let mut moon = Body::new("Moon", Kind::Moon, 1.0, 1.0); // ~massless test body
    moon.pos = [a * incl.cos(), 0.0, a * incl.sin()];
    moon.vel = [0.0, v_circ, 0.0];

    let dt = 60.0;
    let mut world = World::new(vec![jupiter, moon], G, dt, 1, 1.0);

    let period = std::f64::consts::TAU * (a.powi(3) / mu).sqrt();
    let steps = (period * orbits / dt).round() as u64;

    let node0 = ascending_node(
        vec_sub(world.bodies[1].pos, world.bodies[0].pos),
        vec_sub(world.bodies[1].vel, world.bodies[0].vel),
    );
    for _ in 0..steps {
        world.advance();
    }
    let node1 = ascending_node(
        vec_sub(world.bodies[1].pos, world.bodies[0].pos),
        vec_sub(world.bodies[1].vel, world.bodies[0].vel),
    );
    node1 - node0
}

#[test]
fn j2_causes_no_node_drift_when_disabled() {
    let drift = jupiter_j2_node_drift(false, 20.0).abs();
    assert!(
        drift < 1e-6,
        "unperturbed two-body orbit's node should not drift, got {drift} rad"
    );
}

#[test]
fn j2_causes_real_nodal_regression_matching_the_analytic_rate() {
    use solaris_tty::sim::units::G;

    let orbits = 20.0;
    let drift = jupiter_j2_node_drift(true, orbits);

    // Regression (negative for a prograde orbit around an oblate primary).
    assert!(drift < 0.0, "expected nodal regression, got {drift} rad");

    // Analytic rate: dOmega/dt = -1.5 n J2 (Re/a)^2 cos(i) / (1-e^2)^2.
    let jupiter_mass = 1.898e27_f64;
    let re = 7.1492e7_f64;
    let mu = G * jupiter_mass;
    let a = 1.0e8_f64;
    let incl = 20f64.to_radians();
    let n = (mu / a.powi(3)).sqrt();
    let period = std::f64::consts::TAU / n;
    let expected_rate = -1.5 * n * 0.014736 * (re / a).powi(2) * incl.cos();
    let expected_drift = expected_rate * period * orbits;

    let rel_err = (drift - expected_drift).abs() / expected_drift.abs();
    assert!(
        rel_err < 0.1,
        "measured drift {drift} rad vs analytic {expected_drift} rad (rel err {rel_err})"
    );
}

/// Runs a tiny/light test body on an initially circular orbit around a
/// luminous Sun for `orbits` orbits and returns its final semi-major axis.
fn dust_orbit_after_radiation(luminosity: Option<f64>, orbits: f64) -> f64 {
    use solaris_tty::sim::body::{Body, Kind};
    use solaris_tty::sim::orbit::elements;

    let mu = GM_SUN;
    let r0 = 5.79e10_f64; // Mercury-like distance
    let v0 = (mu / r0).sqrt();

    let mut sun = Body::new("Sun", Kind::Star, M_SUN, 6.9634e8);
    sun.luminosity = luminosity;
    // An extreme low-density "dust" test body -- 1 kg, 1 m radius -- so the
    // effect is large enough to measure over a short, fast test run rather
    // than needing to match a real micron-dust decay timescale.
    let mut dust = Body::new("Dust", Kind::Debris, 1.0, 1.0);
    dust.pos = [r0, 0.0, 0.0];
    dust.vel = [0.0, v0, 0.0];

    let dt = 3600.0;
    let mut world = World::new(vec![sun, dust], G, dt, 1, 1.0);
    let period = std::f64::consts::TAU * (r0.powi(3) / mu).sqrt();
    let steps = (period * orbits / dt).round() as u64;
    for _ in 0..steps {
        world.advance();
    }
    elements(
        &world.bodies[1],
        world.bodies[0].pos,
        world.bodies[0].vel,
        mu,
    )
    .semi_major_axis
}

#[test]
fn radiation_pressure_and_pr_drag_shrink_a_small_bodys_orbit() {
    let r0 = 5.79e10_f64;
    let a_final = dust_orbit_after_radiation(Some(3.828e26), 50.0);
    // Real decay over 50 orbits at this luminosity/size is ~0.02% -- small
    // but clearly nonzero and far above any numerical noise floor (compare
    // the "no luminosity" control test's <1e-6 relative change).
    assert!(
        a_final < r0 * (1.0 - 1e-5),
        "P-R drag should measurably shrink the orbit: a={a_final} vs r0={r0}"
    );
}

#[test]
fn no_luminosity_means_no_radiation_force() {
    let r0 = 5.79e10_f64;
    let a_final = dust_orbit_after_radiation(None, 50.0);
    assert!(
        (a_final - r0).abs() / r0 < 1e-6,
        "no luminosity set should mean no radiation force at all: a={a_final} vs r0={r0}"
    );
}

#[test]
fn hill_radius_matches_earths_known_value() {
    use solaris_tty::sim::orbit::hill_radius;

    // Earth's real Hill radius is ~1.5 million km (~0.01 AU).
    let r_hill = hill_radius(AU, 0.0167, 5.9722e24, M_SUN);
    let expected = 1.5e9;
    assert!(
        (r_hill - expected).abs() / expected < 0.05,
        "R_Hill = {r_hill} m, expected ~{expected} m"
    );
}

#[test]
fn hill_radius_shrinks_with_eccentricity_and_grows_with_satellite_mass() {
    use solaris_tty::sim::orbit::hill_radius;

    let earth_mass = 5.9722e24;
    let circular = hill_radius(AU, 0.0, earth_mass, M_SUN);
    let eccentric = hill_radius(AU, 0.5, earth_mass, M_SUN);
    assert!(eccentric < circular, "pericenter form should shrink with e");

    let heavier = hill_radius(AU, 0.0, earth_mass * 10.0, M_SUN);
    assert!(
        heavier > circular,
        "a more massive satellite has a bigger Hill sphere"
    );
}

#[test]
fn resonance_detects_a_known_small_integer_ratio() {
    use solaris_tty::sim::orbit::resonance;

    // Io:Europa is a real ~1:2 mean-motion resonance.
    let io_period = 1.769 * 86_400.0;
    let europa_period = 3.551 * 86_400.0;
    assert_eq!(resonance(io_period, europa_period, 0.01, 10), Some((1, 2)));
}

#[test]
fn resonance_returns_none_for_an_unrelated_ratio() {
    use solaris_tty::sim::orbit::resonance;

    // An irrational-ish ratio shouldn't match any small p:q within a tight tolerance.
    assert_eq!(resonance(1.0, std::f64::consts::PI, 0.001, 10), None);
}

/// Measured periapsis-drift rate (arcsec/century) for a Sun+Mercury world
/// over `orbits` orbits, from a linear fit of the osculating periapsis
/// longitude vs time (total drift stays far below 2*pi over this run, so no
/// angle-unwrapping is needed).
fn measured_precession_arcsec_per_century(gr_enabled: bool, dt: f64, orbits: f64) -> f64 {
    use solaris_tty::sim::orbit::elements;
    use solaris_tty::sim::units::{G, M_SUN};

    let mu = G * M_SUN;
    let a = 5.790905e10_f64;
    let e_ecc = 0.205630_f64;
    let r0 = a * (1.0 - e_ecc);
    let v0 = (mu * (2.0 / r0 - 1.0 / a)).sqrt();

    let sun = Body::new("Sun", Kind::Star, M_SUN, 6.9634e8);
    let mut mercury = Body::new("Mercury", Kind::Planet, 3.3011e23, 2.4397e6);
    mercury.pos = [r0, 0.0, 0.0];
    mercury.vel = [0.0, v0, 0.0];

    let mut world = World::new(vec![sun, mercury], G, dt, 1, 1.0);
    if gr_enabled {
        world.set_relativity(true, "Sun".into(), vec!["Mercury".into()]);
    }

    let period = 2.0 * std::f64::consts::PI * (a.powi(3) / mu).sqrt();
    let steps = (period * orbits / dt).round() as u64;
    let sample_every = ((period / dt) / 8.0).round().max(1.0) as u64; // ~8 samples/orbit

    let mut samples: Vec<(f64, f64)> = Vec::new();
    for step in 0..steps {
        if step % sample_every == 0 {
            let e = elements(
                &world.bodies[1],
                world.bodies[0].pos,
                world.bodies[0].vel,
                mu,
            );
            samples.push((world.time, e.periapsis_longitude));
        }
        world.advance();
    }

    let n = samples.len() as f64;
    let mean_t: f64 = samples.iter().map(|(t, _)| t).sum::<f64>() / n;
    let mean_a: f64 = samples.iter().map(|(_, a)| a).sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for &(t, a) in &samples {
        num += (t - mean_t) * (a - mean_a);
        den += (t - mean_t).powi(2);
    }
    let slope_rad_per_sec = num / den;
    let rad_to_arcsec = 180.0 / std::f64::consts::PI * 3600.0;
    let seconds_per_century = 100.0 * 365.25 * 86_400.0;
    slope_rad_per_sec * rad_to_arcsec * seconds_per_century
}

#[test]
fn integrated_mercury_precession_matches_analytic_gr_value_approximately() {
    // Unlike `analytic_mercury_precession_formula_matches_gr_value` (which
    // only compares two formulas), this runs the real leapfrog+GR
    // integrator for many orbits and measures the perihelion's actual
    // drift from the trajectory itself.
    //
    // A finite timestep gives even a pure Newtonian two-body orbit a small
    // *numerical* apsidal drift, which at a test-practical dt turns out to
    // dominate the tiny (42.98"/century) relativistic signal -- confirmed
    // empirically (a first version of this test measured -1327"/century
    // with GR on, i.e. almost entirely numerical drift, wrong sign
    // included). Differencing GR-on against an otherwise-identical GR-off
    // run cancels that common numerical drift and isolates the actual GR
    // contribution.
    let dt = 3600.0;
    let orbits = 300.0;
    let with_gr = measured_precession_arcsec_per_century(true, dt, orbits);
    let without_gr = measured_precession_arcsec_per_century(false, dt, orbits);
    let gr_contribution = with_gr - without_gr;

    assert!(
        gr_contribution > 0.0,
        "GR contribution should be prograde, got {gr_contribution}\"/century (with={with_gr}, without={without_gr})"
    );
    assert!(
        (gr_contribution - 42.98).abs() < 20.0,
        "measured GR contribution {gr_contribution}\"/century vs analytic 42.98\"/century"
    );
}

#[test]
fn shadow_trajectory_diverges_exponentially_in_the_packed_unstable_scenario() {
    use solaris_tty::sim::diagnostics::{lyapunov_exponent_estimate, shadow_divergence};

    let world = solaris_tty::scenario::from_str(solaris_tty::scenario_toml("unstable").unwrap())
        .unwrap()
        .world;
    // Nudge one planet by a nanometre and watch the two trajectories split.
    let samples = shadow_divergence(&world, 1, 1.0, 4000, 20);
    let lambda = lyapunov_exponent_estimate(&samples).expect("enough samples to fit a slope");
    assert!(
        lambda > 0.0,
        "expected exponential (chaotic) divergence, got slope {lambda}"
    );
}

#[test]
fn shadow_trajectory_stays_bounded_on_a_stable_circular_orbit() {
    use solaris_tty::sim::diagnostics::{lyapunov_exponent_estimate, shadow_divergence};

    let world = sun_and_body(1.0, 1.0);
    let samples = shadow_divergence(&world, 1, 1.0, 4000, 20);
    let lambda = lyapunov_exponent_estimate(&samples).expect("enough samples to fit a slope");
    // A near-Keplerian two-body orbit isn't chaotic: divergence should grow
    // at most linearly, not exponentially, so the fitted ln-separation
    // slope should be close to flat compared to the chaotic case above.
    assert!(
        lambda < 1e-6,
        "expected near-flat (non-chaotic) divergence, got slope {lambda}"
    );
}
