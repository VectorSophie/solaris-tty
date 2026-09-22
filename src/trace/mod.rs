//! Physics-trace text: the signature "show the actual math" panels.
//! v0.1 emitters: load (barycentric) and inspect (per-body two-body math).
//!
//! Traces are plain `Vec<String>` lines so the UI can box them. Compact vs
//! expanded is chosen per call; debug lines come from world diagnostics.

use crate::sim::cr3bp::Cr3bp;
use crate::sim::diagnostics::{lyapunov_exponent_estimate, shadow_divergence};
use crate::sim::gravity::strongest_acceleration_source;
use crate::sim::orbit::{elements, hill_radius, Class};
use crate::sim::World;

/// Barycentric-correction trace shown at scenario load.
pub fn load_lines(v_com: [f64; 3], n: usize) -> Vec<String> {
    vec![
        format!("Loaded {} bodies", n),
        "Barycentric correction:".into(),
        "  V_com = Σmᵢvᵢ / Σmᵢ".into(),
        format!(
            "  V_com = [{}, {}, {}]",
            sci(v_com[0]),
            sci(v_com[1]),
            sci(v_com[2])
        ),
        "  subtracted from all bodies".into(),
        "  → barycentre stays put".into(),
    ]
}

/// Inspect trace for body `i` vs its dominant attractor.
pub fn inspect_lines(world: &World, i: usize, expanded: bool) -> Vec<String> {
    let b = &world.bodies[i];
    let mut out = vec![
        format!("● {}", b.name),
        format!("  m = {} kg", sci(b.mass)),
        format!("  r = {} m", sci(b.radius)),
        format!("  ρ = {} kg/m³", sci(b.density())),
    ];

    let Some(a) = world.orbital_reference(i) else {
        out.push("  (no declared orbital reference)".into());
        return out;
    };
    let att = &world.bodies[a];
    let mu = world.pair_mu(i, a);
    let e = elements(b, att.pos, att.vel, mu);
    let f = world.g * att.mass * b.mass / (e.r * e.r);
    let acc = f / b.mass;

    out.push(String::new());
    out.push(format!("vs {}  (r = {} m)", att.name, sci(e.r)));
    if expanded {
        out.push("  F = G·M·m / r²".into());
        out.push(format!(
            "    = {}·{}·{} / ({})²",
            sci(world.g),
            sci(att.mass),
            sci(b.mass),
            sci(e.r)
        ));
        out.push(format!("    = {} N", sci(f)));
        out.push("  a = F/m".into());
        out.push(format!("    = {} m/s²", sci(acc)));
        out.push("  v_c = √(GM/r)".into());
        out.push(format!("    = {} m/s", sci(e.v_circular)));
        out.push("  v_esc = √(2GM/r)".into());
        out.push(format!("    = {} m/s", sci(e.v_escape)));
    } else {
        out.push(format!("  F = Gm₁m₂/r² = {} N", sci(f)));
        out.push(format!("  a = F/m = {} m/s²", sci(acc)));
        out.push(format!("  v_c   = {} m/s", sci(e.v_circular)));
        out.push(format!("  v_esc = {} m/s", sci(e.v_escape)));
    }
    out.push(format!("  |v| = {} m/s", sci(e.speed)));
    out.push(format!("  e   = {:.3}", e.eccentricity));
    out.push(format!("  {}", e.status()));

    // Hill sphere of the attractor `a`, relative to *its* own parent (if
    // any): is `b` actually inside the region where `a`'s gravity dominates
    // over whatever `a` itself orbits?
    if let Some(grand) = world.orbital_reference(a) {
        let g_body = &world.bodies[grand];
        let a_elements = elements(att, g_body.pos, g_body.vel, world.pair_mu(a, grand));
        let r_hill = hill_radius(
            a_elements.semi_major_axis,
            a_elements.eccentricity,
            att.mass,
            g_body.mass,
        );
        let inside = e.r < r_hill;
        out.push(String::new());
        out.push(format!(
            "  R_Hill({}) = {} m -- {} is {}",
            att.name,
            sci(r_hill),
            b.name,
            if inside {
                "inside it (bound to it, not the Sun)"
            } else {
                "OUTSIDE it"
            }
        ));
    }
    out
}

/// Walk the declared orbital-parent chain from body `i` outward (e.g.
/// Moon -> Earth -> Sun), reporting whether each link is actually
/// gravitationally bound rather than assuming the scenario-authored
/// `parent` field is automatically correct.
pub fn hierarchy_lines(world: &World, i: usize) -> Vec<String> {
    let mut out = vec![format!("Hierarchical binding: {}", world.bodies[i].name)];
    let mut chain = vec![i];
    let mut current = i;
    while let Some(parent) = world.orbital_reference(current) {
        chain.push(parent);
        current = parent;
        if chain.len() > 10 {
            break; // guard against a malformed parent cycle
        }
    }
    if chain.len() == 1 {
        out.push("  (no declared orbital reference)".into());
        return out;
    }
    for pair in chain.windows(2) {
        let (child, parent) = (pair[0], pair[1]);
        let e = elements(
            &world.bodies[child],
            world.bodies[parent].pos,
            world.bodies[parent].vel,
            world.pair_mu(child, parent),
        );
        let status = if e.class == Class::Bound {
            "bound"
        } else {
            "NOT bound -- declared parent doesn't match the physics"
        };
        out.push(format!(
            "  {} -> {} ({status})",
            world.bodies[child].name, world.bodies[parent].name
        ));
    }
    out
}

/// Shadow-trajectory chaos estimate for body `i`: perturb its position by a
/// numerically-real (not sub-ULP) nudge, run a shadow copy of `world`
/// forward, and report the fitted exponential-divergence rate. This runs
/// its own bounded simulation, independent of the live world's rewind
/// history, so it does not affect the world being inspected.
pub fn chaos_lines(world: &World, i: usize) -> Vec<String> {
    const STEPS: u32 = 2000;
    const SAMPLE_EVERY: u32 = 10;
    const NUDGE_M: f64 = 1.0; // metres; see diagnostics::shadow_divergence's note on ULP

    let name = world.bodies[i].name.clone();
    // Chaos characterization doesn't need production integration fidelity;
    // coarsen substeps so this stays interactive-speed on real scenarios
    // (solar.toml's 240 substeps/step would otherwise take ~20s here).
    let mut coarse = world.clone();
    coarse.substeps = 1;
    let samples = shadow_divergence(&coarse, i, NUDGE_M, STEPS, SAMPLE_EVERY);
    let mut out = vec![format!("Shadow-trajectory chaos estimate: {name}")];
    out.push(format!(
        "  {NUDGE_M} m nudge, {STEPS} steps, sampled every {SAMPLE_EVERY}"
    ));
    match lyapunov_exponent_estimate(&samples) {
        Some(lambda) if lambda > 1e-9 => {
            let lyapunov_time_days = 1.0 / lambda / 86_400.0;
            out.push(format!("  λ ≈ {lambda:.3e} /s  (exponential divergence)"));
            out.push(format!(
                "  Lyapunov time ≈ {lyapunov_time_days:.1} days -- chaotic on that timescale"
            ));
        }
        Some(lambda) => {
            out.push(format!("  λ ≈ {lambda:.3e} /s -- bounded, not exponential"));
            out.push("  no measurable chaos over this run".into());
        }
        None => out.push("  not enough separation data to fit a slope".into()),
    }
    out
}

/// Real-world Lagrange-point report for the `primary`/`secondary` pair
/// (e.g. Sun/Earth, Earth/Moon): solves the CR3BP for their current mass
/// ratio and instantaneous separation/phase, then reports each of L1-L5 as
/// a real distance from the secondary and its Jacobi constant. The CR3BP
/// assumes a perfectly circular orbit; using the pair's *current*
/// separation and orbital phase is an instantaneous snapshot, not exact for
/// an eccentric real orbit, but a good approximation for the near-circular
/// pairs this is meaningful for (Sun-Earth e=0.017, Earth-Moon e=0.055).
pub fn lagrange_lines(world: &World, primary: usize, secondary: usize) -> Vec<String> {
    let p = &world.bodies[primary];
    let s = &world.bodies[secondary];
    let dx = s.pos[0] - p.pos[0];
    let dy = s.pos[1] - p.pos[1];
    let separation = (dx * dx + dy * dy).sqrt();
    let phase = dy.atan2(dx);
    let mu = s.mass / (p.mass + s.mass);
    let sys = Cr3bp::new(mu);
    let points = sys.lagrange_points();
    let jacobi = sys.critical_jacobi_constants();
    let names = ["L1", "L2", "L3", "L4", "L5"];

    let mut out = vec![format!(
        "Lagrange points: {} - {} (mu = {:.6e}, separation = {})",
        p.name,
        s.name,
        mu,
        sci(separation)
    )];
    for (i, name) in names.iter().enumerate() {
        let (x, y) = points[i];
        let rel = sys.to_real_position(x, y, separation, phase);
        let dist_from_secondary = ((rel[0] - dx).powi(2) + (rel[1] - dy).powi(2)).sqrt();
        out.push(format!(
            "  {name}: {} m from {} -- C_J = {:.6}",
            sci(dist_from_secondary),
            s.name,
            jacobi[i]
        ));
    }
    out
}

/// ASCII zero-velocity-curve map for the `primary`/`secondary` pair at the
/// Jacobi constant of critical point `at` (0-4 for L1-L5): `.` marks
/// dynamically accessible cells at that energy, `#` marks forbidden ones,
/// `P`/`S` mark the primary/secondary. Sampled on a fixed grid in the
/// co-rotating normalized plane (roughly [-1.5, 1.5] on each axis) --
/// reuses the existing plain-text trace panel rather than adding new
/// braille/contour rendering machinery.
pub fn zero_velocity_lines(
    world: &World,
    primary: usize,
    secondary: usize,
    at: usize,
) -> Vec<String> {
    let p = &world.bodies[primary];
    let s = &world.bodies[secondary];
    let mu = s.mass / (p.mass + s.mass);
    let sys = Cr3bp::new(mu);
    let jacobi = sys.critical_jacobi_constants();
    let names = ["L1", "L2", "L3", "L4", "L5"];
    let c_j = jacobi[at.min(4)];

    const COLS: usize = 61;
    const ROWS: usize = 25;
    const HALF: f64 = 1.5;
    let mut out = vec![format!(
        "Zero-velocity curve: {} - {} at C_J({}) = {:.6}",
        p.name,
        s.name,
        names[at.min(4)],
        c_j
    )];
    for row in 0..ROWS {
        let y = HALF - 2.0 * HALF * row as f64 / (ROWS - 1) as f64;
        let mut line = String::with_capacity(COLS);
        for col in 0..COLS {
            let x = -HALF + 2.0 * HALF * col as f64 / (COLS - 1) as f64;
            let primary_here = (x + mu).hypot(y) < 0.05;
            let secondary_here = (x - 1.0 + mu).hypot(y) < 0.05;
            let ch = if primary_here {
                'P'
            } else if secondary_here {
                'S'
            } else if sys.is_accessible(x, y, c_j) {
                '.'
            } else {
                '#'
            };
            line.push(ch);
        }
        out.push(line);
    }
    out
}

/// Spawn trace for a freshly created body `i`: given values plus initial
/// gravitational analysis against its dominant attractor.
pub fn spawn_lines(world: &World, i: usize) -> Vec<String> {
    let b = &world.bodies[i];
    let mut out = vec![
        format!("✦ Spawned: {}", b.name),
        "Given:".into(),
        format!("  m = {} kg", sci(b.mass)),
        format!("  r = {} m", sci(b.radius)),
        format!("  ρ = m/(4/3πr³) = {} kg/m³", sci(b.density())),
        format!(
            "  x = [{}, {}, {}] m",
            sci(b.pos[0]),
            sci(b.pos[1]),
            sci(b.pos[2])
        ),
        format!(
            "  v = [{}, {}, {}] m/s",
            sci(b.vel[0]),
            sci(b.vel[1]),
            sci(b.vel[2])
        ),
    ];

    let Some(a) = strongest_acceleration_source(&world.bodies, i, world.g) else {
        out.push("(no acceleration source)".into());
        return out;
    };
    let att = &world.bodies[a];
    let mu = world.pair_mu(i, a);
    let e = elements(b, att.pos, att.vel, mu);
    let acc = world.g * att.mass / (e.r * e.r);

    out.push(String::new());
    out.push(format!("Dominant source: {}", att.name));
    out.push("  a = G·M / d²".into());
    out.push(format!(
        "    = {}·{} / ({})²",
        sci(world.g),
        sci(att.mass),
        sci(e.r)
    ));
    out.push(format!("    = {} m/s²", sci(acc)));
    out.push("  v_c   = √(GM/d)".into());
    out.push(format!("        = {} m/s", sci(e.v_circular)));
    out.push("  v_esc = √(2GM/d)".into());
    out.push(format!("        = {} m/s", sci(e.v_escape)));
    out.push(format!("  |v|   = {} m/s", sci(e.speed)));
    out.push(String::new());
    out.push(format!("Status: {}", e.status()));
    out
}

/// Rich details card for a body (right-click / inspect). Mixes static metadata
/// with live-computed orbital elements.
pub fn details_lines(world: &World, i: usize) -> Vec<String> {
    use crate::sim::units::AU;
    let b = &world.bodies[i];
    let kind = match b.kind {
        crate::sim::body::Kind::Star => "star",
        crate::sim::body::Kind::Planet => "planet",
        crate::sim::body::Kind::Moon => "moon",
        crate::sim::body::Kind::Satellite => "satellite",
        crate::sim::body::Kind::Debris => "debris",
    };
    let mut out = vec![format!("{} · {}", b.name, kind)];
    if let Some(a) = &b.about {
        out.push(a.clone());
    }
    out.push("─".repeat(30));

    let earth_masses = b.mass / 5.9722e24;
    let surface_g = world.g * b.mass / (b.radius * b.radius);
    out.push(format!(
        "mass     {} kg  ({} M⊕)",
        sci(b.mass),
        fmt(earth_masses)
    ));
    out.push(format!("radius   {} km", fmt(b.radius / 1e3)));
    out.push(format!("density  {} kg/m³", fmt(b.density())));
    out.push(format!("surf. g  {} m/s²", fmt(surface_g)));
    if let Some(t) = b.axial_tilt {
        out.push(format!("axial ⌀  {}°", fmt(t)));
    }
    if let Some(r) = b.rotation_hours {
        let dir = if r < 0.0 { " (retro)" } else { "" };
        out.push(format!("rotation {} h{}", fmt(r.abs()), dir));
    }
    if let (Some(ri), Some(ro)) = (b.ring_inner, b.ring_outer) {
        out.push(format!("rings    {}–{} R", fmt(ri), fmt(ro)));
    }

    if let Some(a) = world.orbital_reference(i) {
        let att = &world.bodies[a];
        let e = elements(b, att.pos, att.vel, world.pair_mu(i, a));
        out.push(format!("orbits {}:", att.name));
        if e.semi_major_axis.is_finite() && e.semi_major_axis > 0.0 {
            out.push(format!(
                "  a = {} km ({} AU)",
                sci(e.semi_major_axis / 1e3),
                fmt(e.semi_major_axis / AU)
            ));
            let q = e.semi_major_axis * (1.0 - e.eccentricity);
            let ap = e.semi_major_axis * (1.0 + e.eccentricity);
            out.push(format!(
                "  peri/apo = {} / {} km",
                sci(q / 1e3),
                sci(ap / 1e3)
            ));
        }
        out.push(format!(
            "  e = {:.4}   i = {:.2}°",
            e.eccentricity,
            e.inclination.to_degrees()
        ));
        out.push(format!("  |v| = {} km/s", fmt(e.speed / 1e3)));
        if let Some(p) = e.period() {
            let days = p / 86400.0;
            if days > 900.0 {
                out.push(format!("  period = {} yr", fmt(days / 365.25)));
            } else {
                out.push(format!("  period = {} d", fmt(days)));
            }
        }
        out.push(format!("  {}", e.status()));
    }
    out
}

/// Fixed-ish decimal formatter that stays readable across magnitudes.
fn fmt(x: f64) -> String {
    let a = x.abs();
    if a != 0.0 && !(0.01..1e5).contains(&a) {
        format!("{:.3e}", x)
    } else if a >= 100.0 {
        format!("{:.0}", x)
    } else {
        format!("{:.2}", x)
    }
}

/// Explain an osculating orbit whose periapsis intersects the bodies' combined
/// physical radii. This is geometry, not a dissipative orbital-decay model.
pub fn surface_intersection_lines(world: &World, i: usize) -> Vec<String> {
    let b = &world.bodies[i];
    let mut out = vec![format!(
        "⚠ Surface-intersecting osculating trajectory: {}",
        b.name
    )];
    if let Some(a) = world.orbital_reference(i) {
        let att = &world.bodies[a];
        let e = elements(b, att.pos, att.vel, world.pair_mu(i, a));
        let q = e.semi_major_axis * (1.0 - e.eccentricity);
        let contact = att.radius + b.radius;
        out.push("  periapsis q = a(1 − e)".into());
        out.push(format!(
            "    = {} · (1 − {:.3})",
            sci(e.semi_major_axis),
            e.eccentricity
        ));
        out.push(format!("    = {} km", sci(q / 1e3)));
        out.push(format!(
            "  contact radius R₁+R₂ = {} km",
            sci(contact / 1e3)
        ));
        out.push("  q < R₁+R₂ → current two-body osculating path intersects the surfaces".into());
        out.push(String::new());
        out.push(format!(
            "Status: surface-intersecting estimate relative to {}; perturbations can change it",
            att.name
        ));
    }
    out
}

/// Roche-limit trace for body `i` against primary `p`.
pub fn roche_lines(world: &World, i: usize, p: usize) -> Vec<String> {
    let m = &world.bodies[i];
    let pri = &world.bodies[p];
    let d = crate::sim::body::vec_len(crate::sim::body::vec_sub(m.pos, pri.pos));
    let Some(estimates) = crate::sim::tides::roche_estimates(pri, m) else {
        return vec!["Roche estimates unavailable — invalid body density".into()];
    };
    let mut out = vec![
        "Idealized Roche-limit estimates".into(),
        format!("  rigid sphere (1.26): {} m", sci(estimates.rigid)),
        format!("  fluid synchronous (2.44): {} m", sci(estimates.fluid)),
        "  real disruption also depends on strength, spin, and structure".into(),
    ];
    if d < estimates.rigid {
        out.push(format!(
            "  {} at {} m: inside both idealized estimates",
            m.name,
            sci(d)
        ));
    } else if d < estimates.fluid {
        out.push(format!(
            "  {} at {} m: between rigid and fluid estimates",
            m.name,
            sci(d)
        ));
    } else {
        out.push(format!(
            "  {} at {} m: outside both idealized estimates",
            m.name,
            sci(d)
        ));
    }
    out
}

/// The correct helical model (fires when entering the `helical` view).
pub fn helix_lines() -> Vec<String> {
    vec![
        "Helical model — the REAL one ✓".into(),
        "  Sun drifts ~230 km/s around the galaxy (a smooth path)".into(),
        "  ecliptic tipped ~60° to that motion — not 90°".into(),
        "  planets trace true helices as the Sun moves".into(),
    ]
}

/// The debunked "vortex" model (fires when entering the `vortex` view).
pub fn vortex_lines() -> Vec<String> {
    vec![
        "\"Vortex\" model — the viral video ❌ DEBUNKED".into(),
        "  ✗ Sun does NOT corkscrew toward/away from the galactic center".into(),
        "  ✗ orbits tipped 60°, not 90° perpendicular".into(),
        "  ✗ mixes rotating and inertial frames".into(),
        "  press c for the honest helix — what actually happens".into(),
    ]
}

/// Escape trace: fired when a body crosses onto an unbound trajectory.
pub fn escape_lines(world: &World, i: usize) -> Vec<String> {
    let b = &world.bodies[i];
    let mut out = vec![format!("✦ Escape detected: {}", b.name)];
    if let Some(a) = world.orbital_reference(i) {
        let att = &world.bodies[a];
        let e = elements(b, att.pos, att.vel, world.pair_mu(i, a));
        out.push("  ε = v²/2 − μ/r".into());
        out.push(format!(
            "    = ({})²/2 − {}/{}",
            sci(e.speed),
            sci(e.mu),
            sci(e.r)
        ));
        out.push(format!("    = {} J/kg", sci(e.specific_energy)));
        out.push(format!(
            "  |v| = {} km/s  (v_esc = {} km/s)",
            sci(e.speed / 1e3),
            sci(e.v_escape / 1e3)
        ));
        out.push(String::new());
        out.push(format!(
            "Status: unbound from {} — {}",
            att.name,
            e.status()
        ));
    }
    out
}

/// GR trace for body `i` relative to the world's GR source.
pub fn gr_lines(world: &World, i: usize) -> Vec<String> {
    use crate::sim::units::C_LIGHT;
    let mut out = vec![format!(
        "Restricted 1PN Schwarzschild correction (source: {})",
        if world.gr_source.is_empty() {
            "Sun"
        } else {
            &world.gr_source
        }
    )];
    let src = world.find_body(&world.gr_source).or_else(|| {
        world
            .bodies
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.mass.total_cmp(&b.1.mass))
            .map(|(j, _)| j)
    });
    let Some(s) = src else {
        out.push("  (no source body)".into());
        return out;
    };
    if s == i {
        out.push("  (source body — no self-correction)".into());
        return out;
    }
    let b = &world.bodies[i];
    let att = &world.bodies[s];
    let e = elements(b, att.pos, att.vel, world.pair_mu(i, s));
    out.push("  a_GR = (GM/c²r³)[ (4GM/r − v²)r + 4(r·v)v ]".into());
    out.push(format!(
        "  {}: a = {} m, e = {}",
        b.name,
        sci(e.semi_major_axis),
        fmt(e.eccentricity)
    ));
    match e.gr_precession_arcsec_per_century(C_LIGHT) {
        Some(arc) => out.push(format!(
            "  analytic estimate: Δϖ = 6πGM/(c²a(1−e²)) → {} ″/century",
            fmt(arc)
        )),
        None => out.push("  (unbound — no perihelion advance)".into()),
    }
    out
}

/// Edit trace: after a `:set`, show whether the body is now stable, elliptical,
/// escaping, or doomed — the design's "editing velocity" panel.
pub fn edit_lines(world: &World, i: usize) -> Vec<String> {
    let b = &world.bodies[i];
    let mut out = vec![
        format!("✎ Edited: {}", b.name),
        format!("  m = {} kg   r = {} m", sci(b.mass), sci(b.radius)),
        format!("  |v| = {} km/s", sci(b.speed() / 1e3)),
    ];
    if let Some(a) = world.orbital_reference(i) {
        let att = &world.bodies[a];
        let e = elements(b, att.pos, att.vel, world.pair_mu(i, a));
        out.push(format!("At current distance from {}:", att.name));
        out.push(format!(
            "  circular velocity = {} km/s",
            sci(e.v_circular / 1e3)
        ));
        out.push(format!(
            "  escape velocity   = {} km/s",
            sci(e.v_escape / 1e3)
        ));
        out.push(format!(
            "  specific energy ε = {} J/kg",
            sci(e.specific_energy)
        ));
        out.push(String::new());
        out.push(format!("Status: {}", e.status()));
    }
    out
}

/// Collision trace: masses, relative velocity, and the momentum-conserving
/// merge result.
pub fn collision_lines(c: &crate::sim::Collision) -> Vec<String> {
    vec![
        format!("✦ Collision: {} + {}", c.survivor_name, c.other_name),
        format!("  m₁ = {} kg", sci(c.m_survivor)),
        format!("  m₂ = {} kg", sci(c.m_other)),
        format!("  v_rel = |v₁ − v₂| = {} km/s", sci(c.v_rel / 1e3)),
        String::new(),
        format!("Merged body: {}", c.survivor_name),
        "  m = m₁ + m₂".into(),
        format!("    = {} kg", sci(c.merged_mass)),
        "  v = (m₁v₁ + m₂v₂)/(m₁+m₂)".into(),
        format!("    |v| = {} km/s", sci(c.merged_speed / 1e3)),
        "  (momentum conserved)".into(),
    ]
}

/// Debug diagnostics for the developer mode.
pub fn debug_lines(world: &World, steps_per_frame: u32) -> Vec<String> {
    let energy_label = if world.gr_enabled {
        "Newtonian energy proxy (1PN term excluded)"
    } else {
        "energy drift"
    };
    vec![
        "debug".into(),
        format!("  dt = {:.0}s  substeps = {}", world.dt, steps_per_frame),
        "  integrator = leapfrog".into(),
        format!("  {energy_label} = {:+.6}%", world.energy_drift_pct()),
        format!("  sim time = {:.1} d", world.time / 86400.0),
    ]
}

/// Compact scientific notation, e.g. 6.674e-11.
fn sci(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else {
        format!("{:.3e}", x)
    }
}
