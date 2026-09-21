# Phase 18 — Advanced Science Feature Research & Scoping

Research-only pass, no code written. Covers the 13 items in the master
spec's "Phase 18 — FUTURE SCIENCE FEATURES" list. Quantum corrections are
explicitly out of scope per the spec and not discussed here.

## Codebase baseline (what already exists)

Read `src/sim/world.rs`, `gravity.rs`, `orbit.rs`, `diagnostics.rs`,
`tides.rs`, `units.rs`, and `tests/physics_tests.rs` before researching, so
nothing below proposes reinventing something.

- **Gravity**: `gravity::accelerations` is a direct O(n²) pairwise sum with
  Plummer softening (`gravity.rs`). No existing hook for a body-specific
  extra-force term, but the pattern for adding one already exists: GR is
  added as a *second pass* (`add_gr_accelerations`) on top of the base
  Newtonian sum, called from `integrator::forces`. Any new per-body force
  (J2, radiation pressure, P-R drag, tidal) fits this exact pattern.
- **GR**: restricted 1PN (Schwarzschild), source-recoil omitted, already
  implemented and tested. Confirmed **formula-only** for Mercury precession
  (`orbit.rs::gr_precession_arcsec_per_century` and the existing test
  `analytic_mercury_precession_formula_matches_gr_value` construct an
  `Elements` struct by hand from Mercury's textbook a/e and compare two
  *formulas* against each other — the actual leapfrog+GR integrator is never
  run in that test). So "integrated Mercury precession validation" is a
  **genuinely new** test: integrate Mercury for many real orbits with GR on,
  measure the perihelion's actual drift from the trajectory, and compare
  that measured drift to the analytic 42.98″/century value.
- **Roche limit**: `tides.rs::roche_estimates` is a static rigid/fluid
  distance threshold (geometry only, no force). Real tidal *forces*
  (bulge lag, secular a/e evolution, tidal locking) do not exist. So "tides"
  in this Phase 18 list means the dynamical effect, not the existing static
  limit.
- **Orbital elements**: `orbit::elements` already computes eccentricity,
  inclination, specific energy/semi-major-axis, and classification
  (Bound/Parabolic/Hyperbolic) for any two-body pair. This is directly
  reusable for Hill-sphere and resonance diagnostics.
- **No existing**: CR3BP frame, Jacobi constant, Lagrange point solver,
  zero-velocity curves, oblateness/J2, radiation pressure, P-R drag,
  hierarchical-binding detection beyond the existing (2-body-only)
  `orbit::elements`, chaos/Lyapunov diagnostics, JPL Horizons comparison.

---

## 1. Hill-sphere diagnostics

**What it is**: the region around a body within which its own gravity
dominates over a more massive body it orbits (e.g. Earth's Hill sphere
around the Sun contains the Moon's orbit). `R_Hill = a(1-e) * (m/3M)^(1/3)`.

**Implementation**: pure diagnostic function over existing `World` state —
`orbit::elements` already gives `a`, `e`; just needs `m` (satellite mass)
and `M` (attractor mass), both already on `Body`. No new per-step
integration, no new state.

**Cost**: **trivial**. One function in `orbit.rs`, ~10 lines, plus a trace
panel line and a test comparing against a known value (e.g. Earth's Hill
radius ≈ 1.5 million km / 0.01 AU).

**Payoff**: lets `:inspect <Moon>` or the trace panel show "is this moon
inside its parent's Hill sphere" — directly explains *why* a moon stays
bound to a planet rather than the Sun, and gives a real answer to "how far
could a moon orbit before the Sun would steal it."

**Prerequisites**: none.

**Reference**: standard result, e.g. NASA/JPL-style celestial mechanics
references and any textbook (Murray & Dermott, *Solar System Dynamics*).
Formula is universally quoted the same way; no live source needed beyond
confirming the `(1-e)` pericenter-distance convention (some sources use `a`
alone for the circular-orbit approximation — pericenter form is stricter
and already matches this codebase's preference for exact osculating
elements over circular approximations).

---

## 2. Hierarchical binding

**What it is**: determining the *actual* binding structure of a multi-body
system — e.g. in a system with a planet, its moon, and the Sun, correctly
identifying "Moon orbits Earth, which orbits the Sun" rather than naively
picking whichever body currently exerts the strongest instantaneous force
(which can be wrong at certain configurations, or ambiguous for wide
binaries/circumbinary planets).

**Implementation**: the codebase already went through exactly this
correction pre-Phase-2 (`docs/phase2-audit.md` references "declared
orbital-parent preservation" as a protected prior fix). `gravity.rs`
already has `strongest_acceleration_source` with a doc comment explicitly
warning it is "not an orbital-parent inference." A real hierarchical-binding
diagnostic would build on `orbit::elements`'s existing bound/unbound
classification, computed *recursively*: for a target body, check whether
it's bound to its declared parent (`World::orbital_reference`, which uses
the scenario-authored `parent` field, not physics-inferred); if that
parent is itself bound to something else, the chain continues. This is
almost entirely composing functions that already exist — mostly a
diagnostic/reporting layer (e.g. "Moon → Earth → Sun" printed as a chain in
the trace panel), not new physics.

**Cost**: **small**. A recursive walk over `World::orbital_reference` plus
`orbit::elements`'s `Class::Bound` check; a few lines in `trace.rs`.

**Payoff**: makes circumbinary-planet and multi-moon scenarios (the
existing `binary.toml`) show their real hierarchy instead of just a flat
list — directly demonstrates why some systems are naturally hierarchical
and stable (Sun–Earth–Moon) versus chaotic three-body systems.

**Prerequisites**: none technically, but conceptually pairs naturally with
resonance diagnostics (#6) and chaos diagnostics (#12) since all three are
about characterizing *dynamical structure* rather than adding new forces.

**Reference**: general celestial-mechanics concept (see Murray & Dermott
ch. 6 on hierarchical stability); no single canonical formula, this is a
software-design task more than a physics-research one.

---

## 3. CR3BP / Jacobi constant

**What it is**: the Circular Restricted Three-Body Problem — a massless
test particle moving under the gravity of two massive bodies that
themselves orbit their common barycenter in a perfect circle. Standard
practice normalizes units so both masses sum to 1, separation is 1, and
works in a frame **co-rotating** with the two massive bodies (so they
appear fixed). The Jacobi constant `C_J = 2Ω(x,y) - (ẋ² + ẏ²)` (Ω being the
effective/pseudo potential including the centrifugal term) is the one
conserved quantity of this restricted problem and is what makes zero-
velocity curves and Lagrange-point stability analysis possible.

**Implementation**: this is a genuinely **new subsystem**, not an extension
of the existing N-body integrator — CR3BP is a *different, simplified*
model (2 massive bodies on an idealized circular orbit, 1 massless
particle) rather than a diagnostic over the general N-body state. Concretely:
a new module (e.g. `sim::cr3bp.rs`) that (a) picks a mass ratio `mu =
m2/(m1+m2)` for a chosen pair (e.g. Sun–Earth, Earth–Moon — this codebase
already has both pairs as real bodies), (b) works in the co-rotating,
normalized frame, and (c) computes the Jacobi constant for any given
test-particle state in that frame. This does *not* need to replace or
touch the existing general N-body integrator — it can be an entirely
separate, self-contained analytical tool/visualization mode, most useful
applied to the existing Sun–Earth or Earth–Moon pairs already in
`solar.toml`.

**Cost**: **medium**. New module, new coordinate frame/normalization logic,
needs careful unit tests (a real one: verify the 5 known critical Jacobi
values at the 5 Lagrange points match the standard normalized-mu
tabulated values for Sun-Earth, mu ≈ 3.003e-6).

**Payoff**: on its own, not very visible — it's the *foundation* for #4 and
#5 below, which are the actually-visible payoffs.

**Prerequisites**: none, but essentially required before #4 (L1-L5) and #5
(zero-velocity curves) — those are direct outputs of this framework, not
independent features.

**Reference**: [Jacobi Constant — ScienceDirect Topics](https://www.sciencedirect.com/topics/engineering/jacobi-constant);
[The Circular Restricted Three-Body Problem, R. Frnka (NAU)](https://jan.ucc.nau.edu/~ns46/student/2010/Frnka_2010.pdf);
[Restricted Three-Body Problem — ScienceDirect Topics](https://www.sciencedirect.com/topics/mathematics/restricted-three-body-problem).
Uncertainty: multiple equivalent sign/scale conventions exist for `C_J`
across sources (some define it with an opposite sign or a factor of 2
difference) — whichever convention is picked must be used consistently and
documented explicitly in code, the way this codebase already documents its
GR/coordinate conventions.

---

## 4. L1–L5 (Lagrange points)

**What it is**: the five equilibrium points of the CR3BP where a test
particle can stay fixed relative to the two co-rotating massive bodies. L1,
L2, L3 lie on the line through both bodies (found by solving a quintic
polynomial numerically — no closed form); L4 and L5 form equilateral
triangles with the two massive bodies (closed form: exactly 60° ahead/behind
the smaller body, same distance as the separation).

**Implementation**: **directly depends on #3**. L4/L5 are pure geometry
(easy, closed-form, once the co-rotating frame from #3 exists). L1/L2/L3
need a 1-D root-find (Newton's method on the quintic in the normalized
`mu` — well-documented, a few iterations converge to machine precision) —
still small once #3's frame/mu machinery exists.

**Cost**: **small**, contingent on #3 already being done. Without #3 first,
this can't be built independently.

**Payoff**: high and immediately visible — render markers at the real
Sun-Earth L1 (where SOHO/DSCOVR actually sit) and L2 (where JWST actually
sits), or Earth-Moon L4/L5 (candidate dust-cloud/Trojan-asteroid locations).
This is a genuinely compelling, real-world-grounded visualization for a
planetarium-style tool.

**Prerequisites**: #3 (CR3BP/Jacobi constant framework and co-rotating frame).

**Reference**: same as #3; L4/L5 equilateral-triangle result and the L1/L2/L3
collinear quintic are both standard textbook content, consistently
described across the search results above.

---

## 5. Zero-velocity curves

**What it is**: for a given Jacobi constant value, the boundary curves in
the co-rotating plane where a test particle's kinetic energy would have to
be exactly zero — regions outside these curves are dynamically forbidden for
that energy level. As the Jacobi constant decreases through the five
critical values at L1 through L5, the forbidden region topology changes
(this is *why* those points are dynamically special — they're exactly where
the topology of accessible space changes).

**Implementation**: **directly depends on #3** (needs the Jacobi
constant/effective potential machinery) and pairs naturally with #4 (the
curve topology changes are defined *relative to* the L1-L5 critical values).
Rendering-wise: sample the effective potential `Ω(x,y)` on a grid in the
co-rotating plane, contour at the chosen `C_J`, draw as a faint overlay
(this repo already has 2D braille/ASCII rasterization machinery in
`render/`, directly reusable for a contour-ish overlay).

**Cost**: **small-to-medium** once #3 exists (the physics is a direct
byproduct of #3; the added cost here is purely the rendering/sampling
layer, e.g. deciding the grid resolution and how to draw a contour line
in a terminal cell grid).

**Payoff**: visually explains *why* some regions are reachable and some
aren't at a given energy — the direct, intuitive answer to "why doesn't
stuff just fall from the Earth-Moon system into interplanetary space" for
a given approach velocity.

**Prerequisites**: #3, and conceptually best presented together with #4.

**Reference**: same sources as #3/#4.

---

## 6. Resonance diagnostics

**What it is**: identifying mean-motion resonances between two orbiting
bodies (e.g. Io:Europa:Ganymede is a real 1:2:4 Laplace resonance already
present in this codebase's `solar.toml`; Neptune:Pluto is the textbook 3:2;
Kirkwood gaps in the asteroid belt are resonances with Jupiter — directly
relevant to the deferred stylized-belt work, `docs/phase2-research-belt.md`
if that research has landed).

**Implementation**: purely a diagnostic over already-computed orbital
periods. `orbit::Elements::period()` already exists. A resonance detector
just needs: for a pair of bodies, compute `period_a / period_b`, and check
if it's numerically close (within some tolerance) to a small-integer ratio
`p:q` (try p,q up to some small bound like 10). No new integration, no new
per-body state — entirely built from what `orbit.rs` already returns.

**Cost**: **trivial-to-small**. One function, `~20` lines, plus a test
confirming Io:Europa ≈ 1:2 and Europa:Ganymede ≈ 1:2 (both already true in
`solar.toml`, so this test is close to free — it's validating physics the
scenario already has, not adding new physics).

**Payoff**: a real "why does this system look stable / why are there gaps
here" diagnostic — directly explains the Galilean moons' Laplace resonance
that's already sitting unexplained in the existing `jupiter.toml`/
`solar.toml` scenarios, and (if the belt work happens) explains its own
Kirkwood gaps in the same tool.

**Prerequisites**: none. Independent of everything else in this list —
good candidate for an easy early win.

**Reference**: standard celestial-mechanics concept; Laplace resonance and
Kirkwood gaps are both extremely well-documented (see the separate belt
research doc for Kirkwood-specific citations).

---

## 7. Integrated Mercury precession validation

**What it is**: as established in the codebase baseline above, this is
**not yet done** despite there being a same-named-sounding existing test.
The existing test is analytic-formula-vs-analytic-formula. This item means:
actually run the real leapfrog+GR integrator (`World::advance` with
`gr_enabled=true`, sourced on the Sun, targeting Mercury) for enough
simulated centuries to accumulate a measurable perihelion shift, extract
the perihelion longitude from the integrated trajectory at each orbit
(e.g. from successive local minima of `r` via `orbit::elements`), and
compare the *measured* drift rate to the known 42.98″/century value.

**Implementation**: no new physics or new files needed — this is a
**test-only** addition to `tests/physics_tests.rs`, built entirely from
`World::advance`, `orbit::elements`, and existing GR wiring. The nontrivial
part is purely numerical: Mercury's orbital period is ~88 days, so getting
a measurable (non-numerical-noise) precession signal needs many decades to
centuries of *simulated* time, which at `solar.toml`'s real timestep would
be slow — this test should use a coarsened/larger timestep for Mercury
specifically (same "coarsen the integrator settings for test speed" pattern
already used for the equal-time-marker periapsis/apoapsis test added this
session), verified not to break energy conservation too badly at the
coarser step.

**Cost**: **small**, but with real numerical-tuning work (finding a
timestep/substep/duration combination that's both fast enough for a test
suite and still resolves the tiny (~7.5" per orbit direct GR effect,
accumulating to 42.98"/century) perihelion drift above floating-point/
softening noise).

**Payoff**: a genuinely rigorous validation the current GR-formula-only
test cannot provide — it verifies the *integrator*, not just the formula,
matches physical reality. This directly matters if anyone later changes the
integrator (leapfrog → something else) or the softening length.

**Prerequisites**: none, purely additive.

**Reference**: the 42.98″/century value is the standard textbook number for
Mercury's GR-only perihelion advance (already used in this codebase's
existing analytic test); no new source needed, this is a test-methodology
question rather than a new-fact question.

---

## 8. J2 / oblateness

**What it is**: the dominant non-spherical gravitational term from a
body's equatorial bulge (rotational flattening). For Earth, `J2 ≈
1.0826×10⁻³`; Jupiter's is much larger (`J2 ≈ 0.01475`) and is the dominant
non-two-body perturbation on its Galilean moons in reality.

**Implementation**: fits the exact existing extra-force pattern
(`add_gr_accelerations` as the model): a new `add_j2_accelerations(acc,
bodies, g, source, targets)` function in `gravity.rs`, called from
`integrator::forces` alongside the GR pass, using the standard vector form:

```
a_J2 = (3 μ J2 Re² / (2 r⁴)) · { [5(Ĵ·r̂)² − 1] r̂ − 2(Ĵ·r̂) Ĵ }
```

where `μ = G·M_source`, `Re` is the source's equatorial radius, `Ĵ` is the
source's spin-axis unit vector (already computable from the existing
`render::orientation` pole data landed this session, or from a body's
`axial_tilt`), `r̂` is the unit vector from source to target.

**Cost**: **small**. Needs: (a) a new per-body `j2: Option<f64>` field on
`Body`/`BodySpec` (only Earth/Jupiter/Saturn have well-known non-negligible
values worth bothering with), (b) the acceleration function above, (c)
wiring into `integrator::forces`'s existing extra-force call site.

**Payoff**: the single most *physically consequential* item on this whole
list for the systems already in this codebase — J2 is why the Galilean
moons' orbital planes align with Jupiter's equator (not the ecliptic) and
is a measurable, real secular precession of Io/Europa/Ganymede's orbital
nodes. Also directly explains real-world facts like Sun-synchronous Earth
orbits (not currently modeled, but a good "why" for J2 existing at all).

**Prerequisites**: benefits from having `orientation`'s real pole/spin-axis
data (already landed this session) rather than inventing a separate spin
axis representation — should reuse it, not duplicate it.

**Reference**: [J2 Perturbation Satellite Simulation, WiredWhite](https://wiredwhite.com/j2-perturbation-satellite-orbital-dynamics-matlab-simulation/);
formula form matches standard references summarized from the search (e.g.
Vallado, *Fundamentals of Astrodynamics and Applications*). Uncertainty:
multiple equivalent formulations exist (inertial-frame vector form used
above vs. Hill/RSW-frame component form) — the vector form above integrates
more directly into this codebase's existing Cartesian force-accumulation
loop and needs no new frame machinery, so it's the right pick here even
though the RSW form appears more often in satellite-perturbation textbooks.

---

## 9. Radiation pressure

**What it is**: photon momentum transfer from a luminous source pushing on
a body's cross-sectional area — negligible for planets, significant for
small/low-density bodies (a stylized asteroid belt, if built per the
separate belt research doc, is exactly the population where this would
matter for realism, though probably still stylistically skippable there).

**Implementation**: same extra-force pattern again. `F_rad = (L·σ)/(4π r²
c)` outward along the source-to-target line, where `L` is the source's
luminosity, `σ` is the target's cross-sectional area (`π·radius²`), `c` is
light speed (already a constant, `units::C_LIGHT`). Needs a `mass`-relative
"radiation coefficient" per target (`σ/mass`, sometimes called `beta`) to
turn into an acceleration — this needs a `luminosity` field added to `Body`
for stars (analogous to the `light_intensity` field the Stage D lighting
work already flagged as a reasonable future addition, `docs/phase2-audit.md`).

**Cost**: **small**, but has a real per-body data question: real
astrophysical luminosities span such an enormous range relative to display-
only "which bodies are luminous for lighting purposes" that this probably
needs its own physically-motivated default rather than borrowing whatever
convention Stage D's render-only `light_intensity` eventually uses (that one
was explicitly documented as *display-only*, and mixing a display-tuned
brightness value into a real physics force would be a correctness bug —
keep the render-layer intensity and any future physics-layer luminosity as
two separate fields, even if they start from the same real-world number).

**Payoff**: real but a genuinely tiny effect at Solar-System body scales for
anything already in `solar.toml` (only detectable for a rendered belt of
small/low-mass particles, and even then debatable whether it's worth the
complexity for that stylized, non-gravitating population — see #10).

**Prerequisites**: none structurally, but only meaningful once there's a
population of small/low-density bodies to apply it to (the asteroid belt,
if it becomes real `Body`s rather than the recommended non-gravitating
visual-only particles — in which case this item may not even apply, since
the belt is specifically *not* meant to be part of the gravity solver).

**Reference**: [Poynting–Robertson effect — Wikipedia](https://en.wikipedia.org/wiki/Poynting%E2%80%93Robertson_effect)
(covers both radiation pressure and P-R drag together, see #10); REBOUNDx's
`radiation_forces` module description confirms this is exactly the
`radiation pressure + P-R drag` pairing astrophysics code commonly
implements together rather than separately.

---

## 10. Poynting-Robertson drag

**What it is**: the *drag* companion to radiation pressure — because a
moving body sees the source's light slightly aberrated, the radiation force
isn't purely radial; it has a small component opposing the body's orbital
velocity, causing a slow, real orbital decay (this is a real mechanism for
removing small dust particles from the Solar System over long timescales).

**Implementation**: extends #9's radiation-pressure term with the velocity-
dependent piece: `F_PR ≈ -(F_rad/c)·[v_r·r̂ + v]` (radial and transverse
velocity components both contribute drag). Same call site as #9 — in
practice these are one combined force module, not two separate ones (this
matches REBOUNDx's own `radiation_forces` module, which the search results
confirm bundles both effects together rather than treating them as
independent add-ons).

**Cost**: **small**, additive to #9 — implement together, not separately.

**Payoff**: demonstrates a real, secular (slow, cumulative) orbital decay
mechanism distinct from tidal decay (#11) — useful contrast if both are
ever shown side by side (radiation-driven decay dominates for small/light
bodies, tidal decay dominates for close/massive pairs).

**Prerequisites**: #9 (same force module).

**Reference**: same as #9.

---

## 11. Tides (dynamical, not the existing static Roche limit)

**What it is**: the real tidal *force* from a lagged bulge — because a
body's tidal bulge doesn't align perfectly with the line to its perturber
(due to the perturber's own rotation/finite response time), there's a
torque that transfers angular momentum, causing (depending on whether the
satellite orbits faster or slower than the primary spins) either orbital
decay and eventual tidal locking (e.g. our Moon receding from Earth today
because Earth spins faster than the Moon orbits — wait, correction: Earth's
rotation is *faster* than the Moon's orbital period, so the tidal bulge
leads the Moon, which accelerates it outward — this is the real, measured
~3.8 cm/year Earth-Moon recession) or infall (e.g. Neptune's Triton, which
this repo just added this session, orbits *retrograde* — its tidal
interaction with Neptune is actively shrinking its orbit and it is expected
to eventually cross Neptune's Roche limit and break apart, a genuinely
striking real fact directly connected to a body already in this codebase).

**Implementation**: this is the **most involved** item on the list. A
proper constant-time-lag or constant-Q tidal model needs: (a) a per-body
spin state distinct from its orbital state (spin rate + spin axis — partly
covered by the existing `axial_tilt`/`rotation_hours` display-only fields,
but those aren't currently *evolved* by any force, they're static display
parameters) so tides can exchange angular momentum between orbit and spin,
(b) a tidal `Q` or lag-angle parameter per body pair (real values are only
loosely known even for Solar-System bodies), (c) the force/torque itself.
This isn't just "add one force function" like J2/radiation — it requires
promoting spin state from a cosmetic display parameter to something the
physics engine actually tracks and evolves, which touches `Body`, the
integrator, and `World::advance`'s per-substep bookkeeping.

**Cost**: **large**. Realistically the biggest single item here.

**Payoff**: very high *conceptually* (the Triton-doom and Earth-Moon-
recession stories are both genuinely compelling, real, and already tied to
existing bodies in this codebase) but the effect is real-world *slow*
(millions of years) — meaningful visualization would need either dramatic
time-acceleration or a separate "long-term secular evolution" display mode
rather than the interactive real-time simulation, which is a design
question beyond just implementing the force.

**Prerequisites**: benefits from spin-state work that doesn't currently
exist (spin is currently purely cosmetic/display, per Stage B's
`render::orientation`, explicitly separated from physics per that stage's
own design principle — "Separate translational physics state from
rotational display/orientation state"). Promoting spin from display-only to
physically evolved is a real architectural decision, not just a bugfix.

**Reference**: [Poynting–Robertson effect — Wikipedia](https://en.wikipedia.org/wiki/Poynting%E2%80%93Robertson_effect)
for contrast; REBOUNDx's `tides_spin` module description ("consistently
tracks both the spin and orbital evolution of bodies under constant-time-lag
tides") confirms this is exactly the scope real N-body tools treat it at —
i.e. this is a recognized, nontrivial subsystem in comparable software, not
this assessment overstating the cost.

---

## 12. Chaos / shadow trajectory

**What it is**: characterizing sensitive dependence on initial conditions —
running two near-identical initial states and measuring how fast they
diverge (a Lyapunov-exponent-style diagnostic), useful for showing that some
configurations (the existing `unstable.toml`, `kozai.toml` scenarios) are
genuinely chaotic while others (the Solar System's real planets, over
human timescales) are not.

**Implementation**: no new physics — literally run `World::advance` twice
from two initial conditions differing by a tiny perturbation (e.g. one
body's position nudged by nanometers), and track the growing separation
distance over time (exponential growth ⇒ chaotic; bounded/linear ⇒ stable).
This needs `World` to support cloning full state cheaply, which
`World::snapshot`/`restore` already do (though those explicitly drop
trails — fine, trails aren't needed for this diagnostic).

**Cost**: **small**. Mostly a diagnostic/reporting tool over existing
`World` state; the one real design decision is how to present divergence
growth (log-distance-vs-time plot in the trace panel, or a single "estimated
Lyapunov time" number).

**Payoff**: directly demonstrates why `unstable.toml`/`kozai.toml` behave
the way their names claim, with an actual number instead of just an
evocative filename — turns "trust me, this is chaotic" into a measured
result.

**Prerequisites**: none. Independent, another good early-win candidate
alongside resonance diagnostics (#6) and Hill-sphere diagnostics (#1).

**Reference**: standard N-body chaos methodology (shadow-trajectory /
two-particle divergence is the standard cheap proxy for a full Lyapunov
spectrum computation); no single canonical source needed beyond general
N-body dynamics literature (e.g. the well-known result that the Solar
System's inner planets are technically chaotic on ~5 million year
timescales, per Laskar's work, though verifying that specific number wasn't
attempted here since this codebase's existing scenarios (`unstable.toml`)
are deliberately more dramatically unstable than the real Solar System and
don't need century-precision citation to make the diagnostic's point).

---

## 13. JPL Horizons validation

**What it is**: comparing this codebase's simulated body positions against
NASA/JPL's actual ephemeris data (Horizons system) for real dates, as an
independent correctness check beyond internal energy/momentum conservation.

**Implementation**: **test/tooling-only**, no new physics. Two realistic
approaches: (a) manually fetch a handful of JPL Horizons state vectors for
a specific epoch (e.g. J2000.0, which this codebase's scenario `epoch_jd`
field already defaults to — a happy alignment with Stage B's work this
session) for a few bodies, hardcode them as expected values in a test, and
assert this codebase's own initial conditions (or a short integration
forward/backward) land close to them; or (b) build a small offline
comparison script (not part of the test suite, more like
`tools/gen_earth_mask.py`'s pattern) that fetches live Horizons data via its
public API and diffs it against a scenario's initial state. (a) is more
appropriate for a repeatable, CI-friendly regression test; (b) is more
appropriate as a one-off validation exercise, not something to run on every
`cargo test`.

**Cost**: **small** for approach (a) — mostly the manual work of obtaining
correct reference values once, from an authoritative source, at a specific
epoch, and encoding a reasonable tolerance (real ephemeris data is
precise to well beyond what a hand-entered scenario TOML's approximate
orbital elements should be expected to match — the test needs a tolerance
appropriate to "this scenario's approximate elements are in the right
ballpark," not bit-for-bit ephemeris agreement).

**Payoff**: real, independent validation that `solar.toml`'s orbital
elements actually correspond to the real Solar System, not just internally
self-consistent numbers — catches a transcription error (wrong sign,
wrong unit, swapped planet) that internal energy-conservation tests
structurally cannot catch (a self-consistent but wrong scenario still
conserves its own energy).

**Prerequisites**: none, fully independent — but lowest urgency of the
test/diagnostic-only items since `docs/phase2-research.md` (Stage B, this
session) already cross-checked the specific numbers that mattered most
(Earth/Jupiter orientation constants) against IAU WGCCRE directly, and the
existing `--check` command's per-body eccentricity printout already reads
as sane for every body when spot-checked against known values.

**Reference**: JPL Horizons system (ssd.jpl.nasa.gov/horizons) is the
standard authoritative source; not fetched live in this research pass since
this item's cost/payoff assessment doesn't depend on obtaining specific
numbers now, only on scoping the approach.

---

## Recommended implementation order

Grouped by dependency and cost/payoff, not "do everything":

**Cluster A — trivial/small, independent, do first** (each is a self-
contained diagnostic over data the codebase already computes, no new force
model, no new coordinate frame):
1. **Hill-sphere diagnostics** (#1) — trivial, ~10 lines
2. **Resonance diagnostics** (#6) — trivial-to-small, validates the
   Galilean moons' real Laplace resonance already sitting unexplained in
   `solar.toml`
3. **Chaos / shadow trajectory** (#12) — small, gives `unstable.toml` and
   `kozai.toml` an actual measured number instead of just an evocative name
4. **Hierarchical binding** (#2) — small, mostly composing #1/#6's
   diagnostic style with the existing `World::orbital_reference` chain
5. **Integrated Mercury precession validation** (#7) — small, test-only,
   closes a real gap (the existing test never runs the integrator)

These five are independent of each other and of everything else below —
good candidates to do in any order, or in parallel across separate PRs.

**Cluster B — CR3BP family, do together, in this order** (each genuinely
depends on the previous):
6. **CR3BP / Jacobi constant** (#3) — medium, the foundation
7. **L1–L5** (#4) — small once #3 exists
8. **Zero-velocity curves** (#5) — small-to-medium once #3 exists, best
   shown together with #4

This cluster is the highest *visual/conceptual* payoff on the list (real
JWST/SOHO Lagrange points, a genuinely new representation mode) but should
not be started piecemeal — #4 and #5 are not independently buildable
without #3's frame/normalization work done first and done right.

**Cluster C — new force-model additions, independent of each other and of
Clusters A/B, but each touches `gravity.rs`/`integrator.rs`**:
9. **J2 / oblateness** (#8) — small, highest payoff of this cluster
   (explains the Galilean moons' real orbital-plane alignment), and
   naturally reuses this session's `render::orientation` pole data instead
   of duplicating a spin-axis concept
10. **Radiation pressure + Poynting-Robertson drag** (#9 + #10) — small,
    implement as one combined module per how REBOUNDx and the underlying
    physics both treat them; lowest payoff of this cluster for the bodies
    currently in the scenarios (only matters for a future small/light
    population like a stylized belt, which per the belt research is meant
    to be non-gravitating and might not even want this)

**Defer — large, needs an architectural decision first**:
11. **Tides (dynamical)** (#11) — the only item here rated *large*. Needs
    promoting spin from Stage B's deliberately display-only state to
    something the physics engine tracks and evolves — a real design
    decision (does spin become part of `Body`'s integrated state? does it
    get its own lighter-weight integrator step since spin evolves on
    wildly different timescales than orbits?) that shouldn't be bundled
    into "just add a force." Recommend treating this as its own follow-up
    planning pass, not something to start alongside Cluster A/B/C.

**Lowest urgency, do whenever convenient**:
12. **JPL Horizons validation** (#13) — small but not blocking anything and
    not blocked by anything; the highest-leverage numbers (body orientation
    constants) were already independently cross-checked this session via
    IAU WGCCRE directly.
