//! The simulation world: owns bodies and steps them forward.

use super::body::{vec_add, vec_dot, vec_len, vec_scale, vec_sub, Body};
use super::diagnostics;
use super::gravity::accelerations;
use super::integrator::leapfrog_step;

/// Resolved GR configuration for one `advance()` call (indices, not names).
pub struct GrParams {
    pub source: usize,
    pub targets: Vec<usize>,
    pub c: f64,
}

/// A compact capture of world state for rewind (no trails).
#[derive(Clone)]
pub struct Snapshot {
    time: f64,
    energy_ref: f64,
    bodies: Vec<Body>,
}

/// Record of a resolved collision, for the trace panel.
pub struct Collision {
    pub survivor_name: String,
    pub other_name: String,
    pub m_survivor: f64,
    pub m_other: f64,
    pub v_rel: f64,
    pub merged_mass: f64,
    pub merged_speed: f64,
    /// Index of the surviving body after the removal.
    pub survivor: usize,
    /// Index that was removed from the bodies vec.
    pub removed: usize,
}

#[derive(Clone)]
pub struct World {
    pub bodies: Vec<Body>,
    pub g: f64,
    pub dt: f64,        // seconds per step
    pub substeps: u32,  // leapfrog steps per advance()
    pub softening: f64, // m
    pub gr_enabled: bool,
    pub gr_source: String,       // body name; "" when unset
    pub gr_targets: Vec<String>, // empty ⇒ all bodies except the source
    pub time: f64,               // elapsed sim seconds
    /// Reference energy captured at construction, for drift reporting.
    pub energy_ref: f64,
    /// Cached acceleration at current positions, reused across steps.
    acc: Vec<[f64; 3]>,
}

impl World {
    pub fn new(bodies: Vec<Body>, g: f64, dt: f64, substeps: u32, softening: f64) -> Self {
        let acc = accelerations(&bodies, g, softening);
        let energy_ref = diagnostics::total_energy(&bodies, g, softening);
        World {
            bodies,
            g,
            dt,
            substeps: substeps.max(1),
            softening,
            gr_enabled: false,
            gr_source: String::new(),
            gr_targets: Vec::new(),
            time: 0.0,
            energy_ref,
            acc,
        }
    }

    /// Configure the 1PN GR correction. `targets` empty ⇒ all bodies except the
    /// source. Rebuilds cached forces so the change takes effect immediately.
    pub fn set_relativity(&mut self, enabled: bool, source: String, targets: Vec<String>) {
        self.gr_enabled = enabled;
        self.gr_source = source;
        self.gr_targets = targets;
        self.refresh_forces();
    }

    /// Resolve `gr_*` names to indices for the current body layout, or None when
    /// disabled / the source is missing.
    fn gr_params(&self) -> Option<GrParams> {
        if !self.gr_enabled {
            return None;
        }
        let source = self.find_body(&self.gr_source)?;
        let targets: Vec<usize> = if self.gr_targets.is_empty() {
            (0..self.bodies.len()).filter(|&i| i != source).collect()
        } else {
            self.gr_targets
                .iter()
                .filter_map(|n| self.find_body(n))
                .collect()
        };
        Some(GrParams {
            source,
            targets,
            c: crate::sim::units::C_LIGHT,
        })
    }

    /// Remove the net drift of the system's centre of mass so the barycentre
    /// stays put: V_com = Σmᵢvᵢ / Σmᵢ ; vᵢ' = vᵢ − V_com.
    /// Returns V_com (for the load trace). Re-baselines the reference energy.
    pub fn apply_barycentric_correction(&mut self) -> [f64; 3] {
        let total_mass: f64 = self.bodies.iter().map(|b| b.mass).sum();
        if total_mass == 0.0 {
            return [0.0; 3];
        }
        let p = diagnostics::total_momentum(&self.bodies);
        let v_com = [p[0] / total_mass, p[1] / total_mass, p[2] / total_mass];
        for b in &mut self.bodies {
            for (velocity, correction) in b.vel.iter_mut().zip(v_com) {
                *velocity -= correction;
            }
        }
        self.acc = crate::sim::integrator::forces(
            &self.bodies,
            self.g,
            self.softening,
            self.gr_params().as_ref(),
        );
        self.energy_ref = diagnostics::total_energy(&self.bodies, self.g, self.softening);
        v_com
    }

    /// Advance one rendered tick and resolve collisions over each integrated
    /// substep, so fast bodies cannot tunnel through one another.
    pub fn advance(&mut self) -> Vec<Collision> {
        let mut collisions = Vec::new();
        for _ in 0..self.substeps {
            let starts: Vec<[f64; 3]> = self.bodies.iter().map(|body| body.pos).collect();
            let gr = self.gr_params();
            self.acc = leapfrog_step(
                &mut self.bodies,
                &self.acc,
                self.dt,
                self.g,
                self.softening,
                gr.as_ref(),
            );
            self.time += self.dt;
            if let Some((i, j)) = self.swept_collision_pair(&starts) {
                collisions.push(self.merge(i, j));
            }
        }
        collisions
    }

    /// Append current positions (with sim time) to every body's trail.
    pub fn record_trails(&mut self, max_len: usize) {
        let t = self.time;
        for b in &mut self.bodies {
            b.push_trail(max_len, t);
        }
    }

    pub fn total_energy(&self) -> f64 {
        diagnostics::total_energy(&self.bodies, self.g, self.softening)
    }

    pub fn energy_drift_pct(&self) -> f64 {
        diagnostics::energy_drift_pct(self.total_energy(), self.energy_ref)
    }

    pub fn find_body(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|b| b.name == name)
    }

    /// Resolve the scenario-authored orbital reference for `target`.
    pub fn orbital_reference(&self, target: usize) -> Option<usize> {
        let parent = self.bodies.get(target)?.parent.as_deref()?;
        self.find_body(parent)
    }

    /// Standard gravitational parameter for relative two-body motion.
    pub fn pair_mu(&self, target: usize, reference: usize) -> f64 {
        self.g * (self.bodies[target].mass + self.bodies[reference].mass)
    }

    /// Capture the current physical state (trails excluded) for rewind.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            time: self.time,
            energy_ref: self.energy_ref,
            bodies: self.bodies.iter().map(Body::without_trail).collect(),
        }
    }

    /// Restore a previously captured state. Trails are cleared (they regrow).
    pub fn restore(&mut self, snap: &Snapshot) {
        self.time = snap.time;
        self.energy_ref = snap.energy_ref;
        self.bodies = snap.bodies.iter().map(Body::without_trail).collect();
        self.acc = crate::sim::integrator::forces(
            &self.bodies,
            self.g,
            self.softening,
            self.gr_params().as_ref(),
        );
    }

    /// Find the first pair whose swept relative segment crosses the sum of its
    /// radii between `starts` and the current, integrated positions.
    fn swept_collision_pair(&self, starts: &[[f64; 3]]) -> Option<(usize, usize)> {
        let n = self.bodies.len();
        for i in 0..n {
            for j in (i + 1)..n {
                let start_rel = vec_sub(starts[i], starts[j]);
                let end_rel = vec_sub(self.bodies[i].pos, self.bodies[j].pos);
                let delta = vec_sub(end_rel, start_rel);
                let delta2 = vec_dot(delta, delta);
                let fraction = if delta2 > 0.0 {
                    (-vec_dot(start_rel, delta) / delta2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = vec_len(vec_add(start_rel, vec_scale(delta, fraction)));
                if closest < self.bodies[i].radius + self.bodies[j].radius {
                    return Some((i, j));
                }
            }
        }
        None
    }

    /// Merge bodies `i` and `j`; the more massive keeps its identity. Removes
    /// the other, recomputes cached state, and returns the collision record.
    fn merge(&mut self, i: usize, j: usize) -> Collision {
        let (keep, drop) = if self.bodies[i].mass >= self.bodies[j].mass {
            (i, j)
        } else {
            (j, i)
        };
        let a = self.bodies[keep].clone();
        let b = self.bodies[drop].clone();
        let m = a.mass + b.mass;
        let v_rel = vec_len(vec_sub(a.vel, b.vel));
        let com = |ax: [f64; 3], bx: [f64; 3]| {
            [
                (a.mass * ax[0] + b.mass * bx[0]) / m,
                (a.mass * ax[1] + b.mass * bx[1]) / m,
                (a.mass * ax[2] + b.mass * bx[2]) / m,
            ]
        };
        let vel = com(a.vel, b.vel);
        let pos = com(a.pos, b.pos);
        // Volume-preserving radius keeps density sensible.
        let radius = (a.radius.powi(3) + b.radius.powi(3)).cbrt();

        {
            let survivor = &mut self.bodies[keep];
            survivor.mass = m;
            survivor.pos = pos;
            survivor.vel = vel;
            survivor.radius = radius;
            survivor.trail.clear();
        }
        self.bodies.remove(drop);

        // Recompute cached acceleration (length must track body count).
        self.acc = crate::sim::integrator::forces(
            &self.bodies,
            self.g,
            self.softening,
            self.gr_params().as_ref(),
        );
        self.energy_ref = self.total_energy();

        let survivor_idx = if drop < keep { keep - 1 } else { keep };
        Collision {
            survivor_name: a.name,
            other_name: b.name,
            m_survivor: a.mass,
            m_other: b.mass,
            v_rel,
            merged_mass: m,
            merged_speed: vec_len(vel),
            survivor: survivor_idx,
            removed: drop,
        }
    }

    /// Add a body at runtime, recomputing cached acceleration (its length must
    /// track the body count) and re-baselining the reference energy.
    pub fn add_body(&mut self, body: Body) -> usize {
        self.bodies.push(body);
        self.refresh_forces();
        self.bodies.len() - 1
    }

    /// Recompute cached acceleration and re-baseline reference energy after an
    /// in-place edit to a body's mass/position (e.g. via `:set`).
    pub fn refresh_forces(&mut self) {
        self.acc = crate::sim::integrator::forces(
            &self.bodies,
            self.g,
            self.softening,
            self.gr_params().as_ref(),
        );
        self.energy_ref = self.total_energy();
    }
}
