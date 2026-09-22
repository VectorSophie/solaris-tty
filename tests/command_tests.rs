//! `:spawn` / `:inspect` command parsing and execution.

use solaris_tty::command::execute;
use solaris_tty::sim::units::AU;
use solaris_tty::SOLAR_TOML;

fn world() -> solaris_tty::sim::World {
    solaris_tty::scenario::from_str(SOLAR_TOML).unwrap().world
}

#[test]
fn spawn_parses_units_and_adds_body() {
    let mut w = world();
    let n0 = w.bodies.len();
    let out = execute(
        &mut w,
        0,
        "spawn name=Theia mass=6.4e23 pos=1au,0,0 vel=0,29.78km/s,0",
    )
    .expect("spawn ok");
    assert_eq!(w.bodies.len(), n0 + 1);
    let i = out.select.expect("selected new body");
    assert_eq!(w.bodies[i].name, "Theia");
    // 1au → metres, 29.78 km/s → m/s.
    assert!(
        (w.bodies[i].pos[0] - AU).abs() < 1.0,
        "pos {:?}",
        w.bodies[i].pos
    );
    assert!(
        (w.bodies[i].vel[1] - 29_780.0).abs() < 1.0,
        "vel {:?}",
        w.bodies[i].vel
    );
    assert!(out.panel.map(|p| !p.is_empty()).unwrap_or(false));
}

#[test]
fn spawn_defaults_radius_from_mass() {
    let mut w = world();
    let out = execute(&mut w, 0, "spawn mass=6e24 pos=2au,0,0 vel=0,0,0").unwrap();
    let i = out.select.unwrap();
    // Radius derived at ~5500 kg/m³ should be roughly Earth-sized.
    let r = w.bodies[i].radius;
    assert!(r > 5.0e6 && r < 7.0e6, "derived radius {r}");
}

#[test]
fn spawn_requires_mass() {
    let mut w = world();
    assert!(execute(&mut w, 0, "spawn name=Nope pos=1au,0,0").is_err());
}

#[test]
fn inspect_selects_named_body() {
    let mut w = world();
    let out = execute(&mut w, 0, "inspect Mars").unwrap();
    assert_eq!(out.select, w.find_body("Mars"));
    assert!(out.panel.is_some());
}

#[test]
fn hierarchy_shows_the_declared_parent_chain() {
    let mut w = world();
    let out = execute(&mut w, 0, "hierarchy Moon").unwrap();
    assert_eq!(out.select, w.find_body("Moon"));
    let panel = out.panel.unwrap().join("\n");
    assert!(panel.contains("Moon -> Earth"));
    assert!(panel.contains("Earth -> Sun"));
    assert!(panel.contains("bound"));
}

#[test]
fn hierarchy_defaults_to_the_selected_body() {
    let mut w = world();
    let earth = w.find_body("Earth").unwrap();
    let out = execute(&mut w, earth, "hierarchy").unwrap();
    assert_eq!(out.select, Some(earth));
}

#[test]
fn chaos_reports_a_divergence_estimate() {
    let mut w = world();
    let out = execute(&mut w, 0, "chaos Mercury").unwrap();
    assert_eq!(out.select, w.find_body("Mercury"));
    let panel = out.panel.unwrap().join("\n");
    assert!(panel.contains("Shadow-trajectory chaos estimate"));
}

#[test]
fn lagrange_reports_sun_earth_l1_at_the_real_distance() {
    let mut w = world();
    let out = execute(&mut w, 0, "lagrange Sun Earth").unwrap();
    assert_eq!(out.select, w.find_body("Earth"));
    let panel = out.panel.unwrap().join("\n");
    assert!(panel.contains("L1"));
    assert!(panel.contains("L2"));
    assert!(panel.contains("L4"));
    assert!(panel.contains("L5"));

    // Real Sun-Earth L1 sits ~1.5 million km from Earth. Parse it back out
    // to check the whole real-units pipeline (mass ratio -> CR3BP solve ->
    // real-distance mapping), not just that the command doesn't crash.
    let l1_line = panel
        .lines()
        .find(|l| l.trim_start().starts_with("L1:"))
        .unwrap();
    let sci_str = l1_line.split_whitespace().nth(1).unwrap();
    let dist_m: f64 = sci_str.parse().unwrap();
    let expected_km = 1.5e6;
    assert!(
        (dist_m / 1000.0 - expected_km).abs() / expected_km < 0.1,
        "L1 distance {} km, expected ~{expected_km} km",
        dist_m / 1000.0
    );
}

#[test]
fn lagrange_requires_two_known_bodies() {
    let mut w = world();
    assert!(execute(&mut w, 0, "lagrange Sun").is_err());
    assert!(execute(&mut w, 0, "lagrange Nope Earth").is_err());
}

#[test]
fn unknown_command_errors() {
    let mut w = world();
    assert!(execute(&mut w, 0, "frobnicate x=1").is_err());
}

#[test]
fn set_edits_named_body_velocity() {
    let mut w = world();
    let mars = w.find_body("Mars").unwrap();
    let out = execute(&mut w, 0, "set Mars vel=0,50km/s,0").expect("set ok");
    assert_eq!(out.select, Some(mars));
    assert!((w.bodies[mars].vel[1] - 50_000.0).abs() < 1.0);
    assert!(out.panel.map(|p| !p.is_empty()).unwrap_or(false));
}

#[test]
fn set_without_name_edits_selection() {
    let mut w = world();
    let earth = w.find_body("Earth").unwrap();
    execute(&mut w, earth, "set mass=1e25").expect("set ok");
    assert!((w.bodies[earth].mass - 1e25).abs() < 1e18);
}

#[test]
fn vortex_and_helix_traces_are_labeled() {
    let v = solaris_tty::trace::vortex_lines();
    let h = solaris_tty::trace::helix_lines();
    assert!(
        v.iter().any(|l| l.contains("DEBUNKED")),
        "vortex trace must be labeled DEBUNKED"
    );
    assert!(
        h.iter().any(|l| l.contains("REAL")),
        "helix trace must be labeled REAL"
    );
}

#[test]
fn set_gr_toggles_relativity() {
    let mut w = world();
    let on = execute(&mut w, 0, "set gr on").expect("gr on ok");
    assert!(w.gr_enabled);
    assert!(on.panel.map(|p| !p.is_empty()).unwrap_or(false));
    execute(&mut w, 0, "set gr off").expect("gr off ok");
    assert!(!w.gr_enabled);
}

#[test]
fn relativity_output_names_restricted_model_and_energy_proxy() {
    let w = world();
    let mercury = w.find_body("Mercury").unwrap();
    let gr = solaris_tty::trace::gr_lines(&w, mercury)
        .join("\n")
        .to_lowercase();
    let debug = solaris_tty::trace::debug_lines(&w, w.substeps).join("\n");

    assert!(gr.contains("restricted 1pn"));
    assert!(gr.contains("analytic estimate"));
    assert!(debug.contains("Newtonian energy proxy"));
}

#[test]
fn zvc_draws_a_map_with_both_bodies_and_forbidden_cells() {
    let mut w = world();
    let out = execute(&mut w, 0, "zvc Sun Earth L1").unwrap();
    assert_eq!(out.select, w.find_body("Earth"));
    let panel = out.panel.unwrap();
    let grid = panel[1..].join("\n");
    assert!(grid.contains('P'), "primary marker missing");
    assert!(grid.contains('S'), "secondary marker missing");
    assert!(grid.contains('.'), "expected some accessible cells");
    assert!(
        grid.contains('#'),
        "expected some forbidden cells at L1's C_J"
    );
}

#[test]
fn zvc_rejects_an_unknown_point_name() {
    let mut w = world();
    assert!(execute(&mut w, 0, "zvc Sun Earth L9").is_err());
}
