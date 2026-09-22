//! The `:` command line. v0.1 supports `:spawn` and `:inspect`.
//!
//! Syntax:
//!   :spawn [name=Theia] [kind=planet] [mass=6.4e23] [radius=3.4e6]
//!          [pos=0.98au,0,0] [vel=0,31km/s,0]
//!   :inspect <name>
//!
//! Scalar values are SI unless suffixed: distances accept au/km/m, velocities
//! accept km/s or m/s.

use crate::sim::body::{Body, Kind};
use crate::sim::units::AU;
use crate::sim::World;
use crate::trace;

/// Result of running a command: panel lines to show and/or a body to select.
pub struct Outcome {
    pub panel: Option<Vec<String>>,
    pub select: Option<usize>,
}

pub fn execute(world: &mut World, selected: usize, line: &str) -> Result<Outcome, String> {
    let line = line.trim();
    let mut parts = line.split_whitespace();
    let cmd = parts.next().unwrap_or("");
    match cmd {
        "spawn" => spawn(world, parts),
        "inspect" => inspect(world, parts),
        "hierarchy" => hierarchy(world, selected, parts),
        "chaos" => chaos(world, selected, parts),
        "lagrange" => lagrange(world, parts),
        "zvc" => zvc(world, parts),
        "set" => set(world, selected, parts),
        "" => Err("empty command".into()),
        other => Err(format!("unknown command: {other}")),
    }
}

/// `:set [name] key=value...` edits a body in place (the selected body if no
/// name is given). Keys: mass, radius, pos, vel. Re-shows the classification.
fn set<'a>(
    world: &mut World,
    selected: usize,
    parts: impl Iterator<Item = &'a str>,
) -> Result<Outcome, String> {
    let toks: Vec<&str> = parts.collect();
    if toks.is_empty() {
        return Err("usage: set [name] key=value ...".into());
    }
    // `set gr on|off` toggles the world's relativity flag (not a per-body edit).
    if toks
        .first()
        .map(|s| s.eq_ignore_ascii_case("gr"))
        .unwrap_or(false)
    {
        let state = toks.get(1).copied().unwrap_or("");
        let enabled = match state {
            "on" | "true" | "1" => true,
            "off" | "false" | "0" => false,
            _ => return Err("usage: set gr on|off".into()),
        };
        // Default source to the most massive body if none configured yet.
        if world.gr_source.is_empty() {
            if let Some((_, b)) = world
                .bodies
                .iter()
                .enumerate()
                .max_by(|a, c| a.1.mass.total_cmp(&c.1.mass))
            {
                world.gr_source = b.name.clone();
            }
        }
        let source = world.gr_source.clone();
        let targets = world.gr_targets.clone();
        world.set_relativity(enabled, source, targets);
        let panel = if enabled {
            trace::gr_lines(
                world,
                if selected < world.bodies.len() {
                    selected
                } else {
                    0
                },
            )
        } else {
            vec!["Relativity disabled — Newtonian gravity only".into()]
        };
        return Ok(Outcome {
            panel: Some(panel),
            select: None,
        });
    }
    // A leading token without '=' names the target; otherwise edit the selection.
    let (target, kv) = if !toks[0].contains('=') {
        let i = world
            .find_body(toks[0])
            .ok_or_else(|| format!("no body named '{}'", toks[0]))?;
        (i, &toks[1..])
    } else {
        if selected >= world.bodies.len() {
            return Err("no body selected".into());
        }
        (selected, &toks[..])
    };
    if kv.is_empty() {
        return Err("nothing to set".into());
    }

    let mut forces_dirty = false;
    for tok in kv {
        let (key, val) = tok
            .split_once('=')
            .ok_or_else(|| format!("expected key=value, got '{tok}'"))?;
        match key {
            "mass" => {
                let m = parse_scalar(val)?;
                if m <= 0.0 {
                    return Err("mass must be positive".into());
                }
                world.bodies[target].mass = m;
                forces_dirty = true;
            }
            "radius" => world.bodies[target].radius = parse_len(val)?,
            "vel" => world.bodies[target].vel = parse_vec(val, parse_vel)?,
            "pos" => {
                world.bodies[target].pos = parse_vec(val, parse_len)?;
                forces_dirty = true;
            }
            other => return Err(format!("unknown key '{other}'")),
        }
    }
    if forces_dirty {
        world.refresh_forces();
    }
    Ok(Outcome {
        panel: Some(trace::edit_lines(world, target)),
        select: Some(target),
    })
}

fn inspect<'a>(world: &World, mut parts: impl Iterator<Item = &'a str>) -> Result<Outcome, String> {
    let name = parts.next().ok_or("usage: inspect <name>")?;
    let i = world
        .find_body(name)
        .ok_or_else(|| format!("no body named '{name}'"))?;
    Ok(Outcome {
        panel: Some(trace::inspect_lines(world, i, true)),
        select: Some(i),
    })
}

/// `:hierarchy [name]` walks the declared orbital-parent chain (e.g.
/// Moon -> Earth -> Sun), defaulting to the selected body.
fn hierarchy<'a>(
    world: &World,
    selected: usize,
    mut parts: impl Iterator<Item = &'a str>,
) -> Result<Outcome, String> {
    let i = match parts.next() {
        Some(name) => world
            .find_body(name)
            .ok_or_else(|| format!("no body named '{name}'"))?,
        None => {
            if selected >= world.bodies.len() {
                return Err("no body selected".into());
            }
            selected
        }
    };
    Ok(Outcome {
        panel: Some(trace::hierarchy_lines(world, i)),
        select: Some(i),
    })
}

/// `:lagrange <primary> <secondary>` reports the CR3BP Lagrange points for
/// that pair (e.g. `:lagrange Sun Earth`, `:lagrange Earth Moon`).
fn lagrange<'a>(
    world: &World,
    mut parts: impl Iterator<Item = &'a str>,
) -> Result<Outcome, String> {
    let primary_name = parts
        .next()
        .ok_or("usage: lagrange <primary> <secondary>")?;
    let secondary_name = parts
        .next()
        .ok_or("usage: lagrange <primary> <secondary>")?;
    let primary = world
        .find_body(primary_name)
        .ok_or_else(|| format!("no body named '{primary_name}'"))?;
    let secondary = world
        .find_body(secondary_name)
        .ok_or_else(|| format!("no body named '{secondary_name}'"))?;
    Ok(Outcome {
        panel: Some(trace::lagrange_lines(world, primary, secondary)),
        select: Some(secondary),
    })
}

/// `:zvc <primary> <secondary> <L1|L2|L3|L4|L5>` draws an ASCII
/// zero-velocity-curve map at that critical point's Jacobi constant.
fn zvc<'a>(world: &World, mut parts: impl Iterator<Item = &'a str>) -> Result<Outcome, String> {
    let usage = "usage: zvc <primary> <secondary> <L1|L2|L3|L4|L5>";
    let primary_name = parts.next().ok_or(usage)?;
    let secondary_name = parts.next().ok_or(usage)?;
    let point_name = parts.next().ok_or(usage)?;
    let primary = world
        .find_body(primary_name)
        .ok_or_else(|| format!("no body named '{primary_name}'"))?;
    let secondary = world
        .find_body(secondary_name)
        .ok_or_else(|| format!("no body named '{secondary_name}'"))?;
    let at = match point_name.to_uppercase().as_str() {
        "L1" => 0,
        "L2" => 1,
        "L3" => 2,
        "L4" => 3,
        "L5" => 4,
        other => return Err(format!("unknown Lagrange point '{other}', expected L1-L5")),
    };
    Ok(Outcome {
        panel: Some(trace::zero_velocity_lines(world, primary, secondary, at)),
        select: Some(secondary),
    })
}

/// `:chaos [name]` runs a shadow-trajectory divergence estimate for the
/// named body (or the selected one), defaulting to the selected body.
fn chaos<'a>(
    world: &World,
    selected: usize,
    mut parts: impl Iterator<Item = &'a str>,
) -> Result<Outcome, String> {
    let i = match parts.next() {
        Some(name) => world
            .find_body(name)
            .ok_or_else(|| format!("no body named '{name}'"))?,
        None => {
            if selected >= world.bodies.len() {
                return Err("no body selected".into());
            }
            selected
        }
    };
    Ok(Outcome {
        panel: Some(trace::chaos_lines(world, i)),
        select: Some(i),
    })
}

fn spawn<'a>(world: &mut World, parts: impl Iterator<Item = &'a str>) -> Result<Outcome, String> {
    let mut name = "Body".to_string();
    let mut kind = Kind::Planet;
    let mut mass: Option<f64> = None;
    let mut radius: Option<f64> = None;
    let mut pos = [0.0; 3];
    let mut vel = [0.0; 3];

    for tok in parts {
        let (key, val) = tok
            .split_once('=')
            .ok_or_else(|| format!("expected key=value, got '{tok}'"))?;
        match key {
            "name" => name = val.to_string(),
            "kind" => kind = parse_kind(val),
            "mass" => mass = Some(parse_scalar(val)?),
            "radius" => radius = Some(parse_len(val)?),
            "pos" => pos = parse_vec(val, parse_len)?,
            "vel" => vel = parse_vec(val, parse_vel)?,
            other => return Err(format!("unknown key '{other}'")),
        }
    }

    let mass = mass.ok_or("spawn requires mass=")?;
    if mass <= 0.0 {
        return Err("mass must be positive".into());
    }
    // Default radius from mass at a rocky density (~5500 kg/m³) so ρ is sane.
    let radius =
        radius.unwrap_or_else(|| (3.0 * mass / (4.0 * std::f64::consts::PI * 5500.0)).cbrt());

    let mut b = Body::new(name, kind, mass, radius);
    b.pos = pos;
    b.vel = vel;
    b.glyph = '+';
    let i = world.add_body(b);

    Ok(Outcome {
        panel: Some(trace::spawn_lines(world, i)),
        select: Some(i),
    })
}

fn parse_kind(s: &str) -> Kind {
    match s {
        "star" => Kind::Star,
        "moon" => Kind::Moon,
        "satellite" => Kind::Satellite,
        "debris" => Kind::Debris,
        _ => Kind::Planet,
    }
}

/// A plain SI scalar (e.g. mass in kg).
fn parse_scalar(s: &str) -> Result<f64, String> {
    s.parse::<f64>().map_err(|_| format!("bad number '{s}'"))
}

/// A length with optional au/km/m suffix; bare number = metres.
fn parse_len(s: &str) -> Result<f64, String> {
    if let Some(n) = s.strip_suffix("au") {
        Ok(parse_scalar(n)? * AU)
    } else if let Some(n) = s.strip_suffix("km") {
        Ok(parse_scalar(n)? * 1e3)
    } else if let Some(n) = s.strip_suffix('m') {
        parse_scalar(n)
    } else {
        parse_scalar(s)
    }
}

/// A velocity with optional km/s or m/s suffix; bare number = m/s.
fn parse_vel(s: &str) -> Result<f64, String> {
    if let Some(n) = s.strip_suffix("km/s") {
        Ok(parse_scalar(n)? * 1e3)
    } else if let Some(n) = s.strip_suffix("m/s") {
        parse_scalar(n)
    } else {
        parse_scalar(s)
    }
}

/// A 3-vector "a,b,c" where each component is parsed by `f`.
fn parse_vec(s: &str, f: fn(&str) -> Result<f64, String>) -> Result<[f64; 3], String> {
    let comps: Vec<&str> = s.split(',').collect();
    if comps.len() != 3 {
        return Err(format!("expected 3 comma-separated components, got '{s}'"));
    }
    Ok([f(comps[0])?, f(comps[1])?, f(comps[2])?])
}
