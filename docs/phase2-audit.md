# Phase 2 Forensic Audit

Date: 2026-09-21. HEAD at audit: `c9f3c43` ("Implement visual richness pass").

## Environment note

This machine had no working Rust linker at all (no MSVC Build Tools, no MinGW).
Fixed by installing MSYS2 + `mingw-w64-x86_64-gcc` and switching to the
`stable-x86_64-pc-windows-gnu` toolchain (`rustup target add
x86_64-pc-windows-gnu`, `rustup default stable-x86_64-pc-windows-gnu`). Not a
code issue, but it blocked every verification step until resolved.

## Headline finding: HEAD does not compile

`cargo build` fails immediately:

```
error[E0425]: cannot find value `quality` in this scope
  --> src\app.rs:395:22
```

`src/app.rs` builds `RenderOptions { ..., quality: quality }` but no local
variable named `quality` exists anywhere in `app.rs` (verified: that line is
the *only* occurrence of the token `quality` in the whole file). The "visual
richness pass" commit was never even run through `cargo build` before being
committed.

## Confirmed: three orphaned modules, never wired into the crate

`src/render/mod.rs` declares only `camera, cell, framebuffer, scale, scene,
session, starfield, terminal`. It does **not** declare `orientation`,
`quality`, or `surface`, even though those three files exist on disk (184,
60, 115 lines respectively). They are dead files — not part of the crate,
never compiled, never tested by `cargo test` or `cargo clippy`. Every "Phase
2 richness" feature the previous pass claims to add lives in these three
files and therefore **does not exist in the running program**.

Decision: **DELETE all three as they stand.** Salvageable ideas noted below
are reused in a rewrite, not the files themselves.

## Confirmed: duplicate RenderQuality

Two independent `RenderQuality` enums exist:

- `scene::RenderQuality` (`src/render/scene.rs:114`) — Basic/Standard/Advanced,
  has `name()`/`from_name()`/`cycle()`. This is the one actually referenced by
  `render/session.rs` (`RenderOptions.quality`) and loaded from scenario TOML
  (`scenario::loader` → `loaded.quality: String` → `RenderQuality::from_name`).
- `quality::RenderQuality` (dead file, see above) — same three variants, plus
  a `QualityParams` struct with `star_count`, `ring_segments`,
  `old_trail_stride`, `motion_tick_count`, `ambient_light`, `surface_detail`,
  `hard_eclipses`.

Decision: **ONE system.** Keep `scene::RenderQuality` as the enum (already
the load-bearing one), move `QualityParams` from the dead `quality.rs` into
it as the single params table — the *shape* of `QualityParams` is reasonable
and worth keeping, the file it lives in is not.

## Confirmed: quality field is inert — read but never consumed

In `scene::render()`, `quality` is destructured out of `RenderOptions` at
`scene.rs:258` and then **never referenced again in the function** (grep
confirms exactly two hits in the whole file: the destructure and the enum
definition). Ring sampling is hardcoded: `scene.rs:331`, `for k in 0..96`,
independent of quality. Star count, trail stride, ambient light, motion
ticks: none read the quality value. The scenario-level `render.quality`
TOML field sets state that is loaded once and then has zero effect on
output. There is also no CLI `--quality` flag and no interactive `:quality`
command anywhere in `main.rs`/`command.rs`.

Decision: **REWRITE.** Quality must actually gate ring segments, star count,
trail stride, ambient floor, and (later) surface detail. Add CLI + `:quality`
+ cycle key as the spec requires, with scenario < CLI < interactive
precedence.

## Confirmed: orientation model is scientifically broken (dead code, but audit it anyway since a rewrite will reuse its shape)

`orientation.rs` (dead):

- `JUPITER_ORIENTATION.rotation_rate_deg_per_day: 12.557_0` — **wrong**.
  Jupiter's System III rotation period is ~9h55m29.7s ⇒ ~870.5°/day, not
  12.557°/day (off by ~69×; this is not even a clean unit-conversion error
  like an hours/days mixup, it just looks fabricated).
- `ApproximateObliquity::to_uniform_orientation`: `rotation_rate = 360.0 /
  (self.rotation_hours * 3600.0)` — divides by seconds-per-`rotation_hours`
  and calls the result "per day". This is degrees-per-second mislabeled as
  degrees-per-day (a real ~3600× unit bug, distinct from the Jupiter constant
  bug above).
- Same fallback function **hardcodes Jupiter's pole RA/DEC
  (268.05653/64.49538) for every body** regardless of which planet is being
  approximated, and ignores the `axial_tilt` field entirely despite it being
  the whole point of the struct.
- No epoch/time-conversion model exists anywhere in `sim/` or `scenario/`
  (grep for `epoch`/`julian` in `src/sim` and `src/scenario` returns
  nothing). `World.time` is plainly "elapsed sim seconds" (its own doc
  comment, `world.rs:47`) with no declared scenario epoch and no JD
  conversion helper. `orientation.rs` takes a raw `time: f64` and treats it
  as Julian days directly — this would have been a seconds-into-JD unit bug
  the moment it was wired up.

Decision: **REWRITE**, do not patch. Needs: (1) an explicit scenario epoch +
`seconds → Julian Date` conversion helper, tested independently; (2) real
IAU pole/W values sourced from IAU WGCCRE, not invented; (3) fallback
orientation derived from the body's own `axial_tilt`/`rotation_hours`, never
another planet's pole.

## Confirmed: Earth surface is procedural nonsense (dead code)

`surface.rs::earth_albedo`: land/ocean decided by
`lon.sin().abs() > 0.3 || lat.cos().abs() > 0.3` — a trigonometric condition
with no relationship to actual geography. Produces a striped/blobby pattern,
not continents.

Decision: **REWRITE** with a tiny real land mask (Natural Earth 1:110m,
per spec Phase 6), not trig.

## Confirmed: no Great Red Spot — Jupiter is uniform latitude bands only

`surface.rs::jupiter_albedo` computes `band_index` from latitude only, cycles
through 3 flat colors. No longitude term anywhere in the function, so no
GRS, no rotation-dependent feature at all — bands would look identical at
every point in Jupiter's spin. (Also currently unreachable since the module
isn't compiled.)

Decision: **REWRITE** to add a real longitude-based elliptical GRS test per
spec Phase 7, and confirm bands still vary sensibly with latitude.

## Confirmed: lighting uses only the first star

`scene.rs:272`: `.find(|b| b.kind == Kind::Star)` — takes the first star in
iteration order and stops. The repo ships a `binary` scenario
(`assets/scenarios/binary.toml` presumably) that this cannot light correctly.

Decision: **REWRITE** per spec Phase 9 — sum Lambertian contributions from
all luminous bodies, weighted by physical (not compressed) distance.

## Confirmed: screensaver is still the old fixed orbit

`app.rs:376-383`, inside the `if screensaver` block:

```rust
let (r, height) = (24.0, 10.0);
render_session.camera = Camera::looking_at_origin(Vec3::new(
    r * saver_angle.cos(), height, r * saver_angle.sin(),
));
```

Literally the fixed radius-24/height-10 orbit-around-origin the spec
predicted. No focus/camera modes, no cinematic shot director exist anywhere
(no `:focus` command in `command.rs`/`app.rs`).

Decision: **REWRITE** per spec Phase 13/14, but this is later-priority work
(Stage G) — not blocking correctness.

## Dangling debris

`scene.rs:229` — a doc comment `/// Apply surface feature rendering to
suitable planets for enhanced visual quality.` sits above nothing (the
function that used to follow it is gone, confirmed by `cargo fmt --check`
diffing exactly this blank line). Leftover claim of a feature that isn't
there. To be deleted.

## What predates Qwen and must be preserved (verified present, not re-audited in depth here)

Spot-checked via git log (`5f2d1c1` "align special render axes with
simulation coordinates" through `cd6f299` "share rendering across
interactive and headless modes") — these commits are untouched by the
quality/orientation/surface breakage above; the helix/vortex axis logic in
`scene.rs` (`HELIX_DIR_SIM`, `VORTEX_DIR_SIM`, `representation_axis`,
`drift_offset`) and the shared `RenderSession` (`session.rs`) are the load
bearing pre-Qwen foundation and are kept as-is going into the rewrite.

## Subsystem verdicts

| Subsystem | Verdict |
|---|---|
| `render/orientation.rs` (dead) | DELETE the file; REWRITE the model with correct constants + epoch/JD conversion |
| `render/quality.rs` (dead) | DELETE the file; keep `QualityParams` shape, fold into `scene::RenderQuality` |
| `render/surface.rs` (dead) | DELETE the file; REWRITE Earth (real land mask) + Jupiter (bands + GRS) |
| `scene::RenderQuality` | KEEP as the one true enum; WITH CHANGES to actually gate rendering |
| Ring sampling (`scene.rs:331`, hardcoded 96) | REWRITE to read `QualityParams.ring_segments` |
| Lighting (`scene.rs:272`, first-star-only) | REWRITE to multi-star Lambertian sum |
| Screensaver camera (`app.rs`, fixed orbit) | REWRITE (Stage G, not blocking) |
| Helix/vortex axis correction | KEEP, untouched |
| RenderSession | KEEP as the shared boundary |
| Roche/collision/softened-energy/1PN wording | KEEP, out of scope for this pass, not touched |

## Immediate next step

Stage A: fix the build (wire `quality` for real, not just silence the
compiler error), delete the three dead files, and get `cargo test` /
`cargo clippy` running clean as a baseline before any redesign work.

## Stage B: orientation + Earth/Jupiter surface (done)

Research landed in `docs/phase2-research.md` (IAU WGCCRE 2009 report,
Archinal et al. 2011). Rebuilt from scratch, not patched:

- `render/orientation.rs`: correct Earth (W-dot 360.9856235 deg/day) and
  Jupiter System III (870.536 deg/day, not the dead code's fabricated
  12.557) constants, with an explicit `ecliptic -> ICRF equatorial ->
  body-fixed` rotation chain (previously missing entirely) and a documented
  `PoleFrame` distinction so a body's own `axial_tilt`/`rotation_hours`
  fallback (`ApproximateObliquity`) is expressed directly in the simulation's
  ecliptic frame instead of incorrectly borrowing Jupiter's ICRF pole. Fixed
  the real unit bug too: the fallback's rotation rate is now `360 /
  (rotation_hours / 24)` degrees/day, not degrees/second. 10 unit tests
  (full/half rotation, retrograde sign, rewind determinism, pole invariance,
  obliquity tilt, body-fixed round trip, per-body pole distinctness, rate
  units/sign).
- Added `Simulation.epoch_jd` to the scenario schema (default J2000,
  `2451545.0`), threaded through `Loaded` -> `RenderOptions.epoch_jd`. Julian
  Date is computed exactly once per frame:
  `orientation::UniformOrientation::julian_date(epoch_jd, world.time)` — the
  single seconds-to-Julian-Date boundary crossing in the codebase.
- `render/earth_mask.rs`: real Natural Earth 1:110m land polygons rasterized
  to a 180x90 packed bitmask (2025 bytes), replacing the deleted trig-based
  fake continents. Regenerable via `tools/gen_earth_mask.py`. Tested against
  four real-world spot checks (central Africa/Australia = land, mid-Pacific/
  mid-Atlantic = ocean) plus a land-fraction sanity bound.
- `render/surface.rs`: Earth (land mask + polar ice) and Jupiter (latitude
  bands sized to real System III belt/zone ranges, plus a real longitude-
  based elliptical Great Red Spot at -22 deg latitude that drifts westward
  over time — not a hardcoded absolute longitude, and not a screen-space
  decal). 5 unit tests.
- Wired into `scene.rs`'s sphere rasterizer exactly per the spec's pipeline:
  screen pixel -> view-space normal -> render/world space (inverse camera
  rotation) -> simulation ecliptic space (`render_vector_to_sim`, the
  existing Y/Z swap's own inverse) -> body-fixed (`orientation`) -> lat/lon
  -> albedo. Gated by `QualityParams.surface_features` (off at Basic, on at
  Standard/Advanced) so Basic stays a flat fast sphere.
- New end-to-end integration test
  (`earth_shows_land_like_pixels_at_standard_quality_but_not_basic` in
  `tests/render_tests.rs`) renders an isolated single-body Earth world and
  asserts real land-colored pixels appear on its rendered disc at Standard
  quality and not at Basic — this exercises the full pixel pipeline, not
  just the color functions in isolation.

Known limitation, documented rather than engineered around: the per-pixel
world-space normal is derived by inverting the camera's view rotation only.
This is exactness for `Heliocentric`/`Geocentric`/`TopDown` representations
(translation-only reframing) but is a minor approximation under `Synodic`/
`Vortex`/`Helical`, which also apply a display-only rotation to positions —
surface features under those representations may be very slightly misaligned
in longitude. Not worth a general fix for a rare representation+surface
combination; flagged for anyone extending this later.

All checks green: `cargo fmt --check`, `cargo clippy --all-targets
--all-features -- -D warnings`, `cargo test` (80 passed), `cargo run --
--check`.

## Stage D: multi-star lighting (done)

`scene.rs` no longer picks the first `Kind::Star` and stops. `weighted_lights`
now sums a Lambertian term per star, weighted by physical (simulation-space,
metres) inverse-square distance — never the compressed render-space
distance, which would make brightness depend on the display scale mode.
Weights are normalized to sum to 1, so a single-star scene reduces exactly
to the old `max(N.L, 0)` term (no regression for every non-binary scenario).
A body with no luminous stars in view is fully ambient rather than
crashing or defaulting to a fake light at the origin.

ponytail: all stars are equal brightness (no per-body `light_intensity`
field) — the binary scenario's two comparable-mass suns don't need one; add
it if an unequal-brightness multi-star scenario shows up.

New test `second_star_measurably_brightens_a_binary_lit_planet`: a synthetic
planet lit by one star, then by two stars on opposite sides, asserts total
disc luminance increases by more than 5% — the mandatory "second star must
measurably affect lighting" check from the spec.

## Stage F: equal-simulation-time motion markers (done)

`QualityParams.motion_tick_count` existed but nothing read it. Added
`equal_time_targets`/`interpolate_trail_at` (pure functions over a body's
`(pos, time)` trail) and a render pass that plots a bright marker at N
equally-*time*-spaced points across each body's recorded trail span —
Kepler's second law made visible: markers land farther apart near periapsis
(faster) and closer together near apoapsis (slower), independent of how
densely trail samples happen to be recorded.

Skipped for `Helical`/`Vortex`: their `drift_offset` displacement is keyed
to integer trail-sample *index* age (a deliberate pre-existing design so the
timestep can change without stretching the corkscrew), and an interpolated
marker between two samples doesn't have a well-defined index. The spec
already prefers a wide, undecorated composition for those views, so this
isn't a real loss — documented in code rather than engineered around.

Tests: `equal_time_targets_are_evenly_spaced_in_time_not_index` (targets
land at even time fractions regardless of irregular recording intervals),
`interpolate_trail_at_linearly_blends_bracketing_samples`, and the mandatory
spec test `equal_time_marker_spacing_is_wider_at_periapsis_than_apoapsis`
(built from Mercury's real e=0.206 orbit in `SOLAR_TOML`). That last test
initially took 95s because it inherited the scenario's fine integration
settings (dt=300s, 240 substeps) for a debug-build O(n^2) sim it didn't
need — coarsened to dt=3600s/1 substep for the test only, dropping it to
~0.04s with no change to what it verifies (orbit shape, not integration
precision).

## Stage G: camera focus + cinematic screensaver (done)

Replaced the literal `let (r, height) = (24.0, 10.0);` fixed orbit-around-
origin screensaver with `render/screensaver.rs`'s `ShotDirector`: a fixed,
deterministic shot list (Wide -> Earth -> Jupiter -> Saturn rings -> Neptune
-> Wide, never randomized), each held 6s with a 2s smooth position/target
lerp between shots. Only bodies actually present in the loaded scenario get
a shot (a scenario with no Earth just skips that shot, never crashes).
`Helical`/`Vortex` representations stay on the wide shot throughout, per the
spec's explicit "don't destroy those representations with constant
closeups" -- a close-up would clip the very drift geometry those views
exist to show.

Also added `:focus <Body>` / `:focus off` as an interactive command
(app/render state, not simulation state) — the camera recenters on the
named body every frame using the same close-up framing as the screensaver's
own shots, independent of the screensaver's shot director.

Tests: missing bodies fall back to wide-only, Vortex stays wide even with
every closeup body present, two directors given identical tick counts
produce bit-identical camera poses (determinism), and no single frame-to-
frame camera step exceeds a bounded distance across a shot transition (no
hard cuts).

## Stage E: quality benchmark harness (done)

Added `--bench-render`, separate from the existing physics-only `--bench`.
Measures the three costs the spec asks to be kept apart -- physics-step
time, scene-draw time, framebuffer-composition time -- across the required
cases (solar at Basic/Standard/Advanced, jupiter/binary/vortex at Advanced).
Sample run on this machine:

```
scene      quality       physics/f       draw/f  composite/f
solar      basic           3.697ms      0.520ms      0.080ms
solar      standard        3.681ms      0.898ms      0.080ms
solar      advanced        3.787ms      1.391ms      0.082ms
jupiter    advanced        0.134ms      0.433ms      0.077ms
binary     advanced        0.089ms      0.320ms      0.077ms
vortex     advanced        3.693ms      1.814ms      0.083ms
```

Confirms quality is doing real work: draw time on `solar` scales ~2.7x from
Basic to Advanced (ring segments, trail density, surface sampling), while
physics time is flat across quality levels for the same scene -- exactly the
spec's requirement that quality never touches physics.

## Stage H: headless snapshot (partial, done)

Added `solaris-tty snapshot <path> [scene=][focus=][quality=][scale/
representation/fill flags]`, extending `RenderSession` (kept as the shared
boundary, no competing abstraction) rather than replacing it. Format is
chosen by extension: `.txt` (plain grid, via the existing `to_text()`) or
`.ansi` (colored escape sequences, via the existing `to_ansi()` used by
`--record`) — both zero new dependencies.

`.png` is explicitly NOT implemented: this crate has no image-encoding
dependency (`Cargo.toml` has `glam`/`crossterm`/`serde`/`toml`/`anyhow`
only), and generating a raster image from scratch isn't a reasonable ask —
it needs a real crate (e.g. `image`), which is a dependency decision for
the user to make, not one to add silently. `snapshot foo.png` fails with a
clear error naming the supported extensions instead of pretending to
support it.

Tests: `snapshot_writes_txt_and_ansi_deterministically` (both formats
produce non-empty, correctly-shaped output) and
`snapshot_rejects_unsupported_extension`.

### Not yet done (deferred, tracked in the roadmap)

- `.png` snapshot format (needs an image-encoding dependency — ask before
  adding).
- `export` (mp4/gif) — long-term per the spec, needs `.png`/frame-sequence
  work first.

## Stage I: Solar-system richness (partial, done)

Added the two bodies the spec names as "strong candidates":

- **Triton**: real orbital elements (a=354,759 km, e=0.000016, i=156.885
  deg relative to Neptune's equator — retrograde). New test
  `triton_orbits_neptune_retrograde` computes its actual osculating elements
  from the loaded scenario and asserts inclination exceeds 90 degrees and
  it's bound to Neptune specifically (not the Sun) — this is the whole
  scientific point of adding it, not just "a body exists named Triton".
- **Ceres and Vesta**: real orbital elements (a/e/i, mass, radius) as full
  heliocentric bodies between Mars and Jupiter, where they physically
  belong.

`solar_toml_parses_and_has_expected_bodies` updated from 17 to 20 bodies;
energy conservation and all other scenario tests still pass unchanged
(3 more O(n^2) gravity pairs on a body count this small is immaterial).

## Phase 18 Cluster A: independent advanced-science diagnostics (done)

Per `docs/phase2-research-advanced-science.md`'s recommended order, the five
independent, no-new-force-model items:

- **Hill-sphere diagnostics** (`orbit::hill_radius`, pericenter-distance
  form `a(1-e)(m/3M)^(1/3)`). Wired into `:inspect`: shows the attractor's
  own Hill radius relative to *its* parent and whether the inspected body
  is actually inside it (e.g. inspecting the Moon shows Earth's ~1.5
  million km Hill radius and confirms the Moon sits well inside it).
- **Resonance diagnostics** (`orbit::resonance`, smallest-denominator p:q
  search over period ratios). New test confirms the real Io:Europa and
  Europa:Ganymede ~1:2 Laplace resonance already present in `jupiter.toml`
  -- validates physics the scenario already had, not new physics.
- **Hierarchical binding** (`trace::hierarchy_lines`, new `:hierarchy`
  command): walks the declared parent chain (e.g. Moon -> Earth -> Sun)
  and checks each link is *actually* gravitationally bound, not just
  scenario-authored.
- **Chaos / shadow trajectory** (`sim::diagnostics::shadow_divergence` +
  `lyapunov_exponent_estimate`, new `:chaos` command): perturbs a body by a
  numerically-real nudge (found the hard way -- the research doc's
  suggested "nanometre" nudge is silently a no-op at f64 precision for an
  AU-scale position; 1 metre is both physically negligible and
  representable) and fits an exponential-divergence rate from a shadow
  copy. Confirmed `unstable.toml` measurably chaotic (positive Lyapunov
  exponent) and a plain circular orbit is not. `World` gained `#[derive(
  Clone)]` to support running the shadow copy.
- **Integrated Mercury precession validation**: the existing test only
  compared two formulas: never ran the integrator. The new test does --
  Sun+Mercury, GR on, ~300 real integrated orbits, periapsis longitude
  fitted by linear regression against time. First attempt measured
  -1327"/century (wrong sign, 31x too large): a finite timestep gives even
  a pure Newtonian orbit numerical apsidal drift that swamps the tiny real
  42.98"/century GR signal. Fixed by differencing GR-on against an
  otherwise-identical GR-off run of the same duration, which cancels the
  common numerical drift and isolates the actual GR contribution --
  correctly prograde and within tolerance of 42.98"/century.

All interactive commands run in well under a second even on real scenarios
(the chaos diagnostic initially took ~20s on `solar.toml`'s real 240-
substep timestep; fixed by coarsening substeps for the diagnostic's own
internal shadow run, matching the "coarsen integration for
speed/measurement, not for the answer" pattern used earlier this session
for the periapsis/apoapsis motion-marker test).

**Stylized asteroid belt: now implemented** (`render/belt.rs`), after
dedicated research (`docs/phase2-research-belt.md`: Kirkwood gap locations
and Jupiter resonances, real belt zone structure, Rayleigh eccentricity/
inclination distributions). Visual-only and analytically Kepler-propagated
via the existing `sim::kepler::state_from_elements` -- never added to
`World.bodies`, never touches the O(n^2) gravity solver. A tiny inline
deterministic PRNG (SplitMix64, fixed-seeded, no new dependency) generates
~120-250 particles (gated by `QualityParams.belt_particle_count`, 0 at
Basic) via rejection sampling that thins the four strong Kirkwood gaps
(3:1, 5:2, 7:3, 2:1) and tapers at both edges instead of a hard cutoff.
Rendered only when a body literally named "Sun" exists in the scene
(correctly skips `binary`/`jupiter`, which don't have one). 5 unit tests
including a large-sample statistical check that gap centres are measurably
thinner than their neighbors, and a Kepler-period round-trip check.

## Phase 18 Cluster C: J2 oblateness + radiation pressure/P-R drag (done)

Both follow the exact existing extra-force pattern (`add_gr_accelerations`
as the model): new functions in `gravity.rs`, wired into
`integrator::forces` as automatic extra passes (no separate opt-in config
like GR needs -- they activate whenever a body declares `j2`/`luminosity`).

- **J2** (`gravity::add_j2_accelerations`): standard vector form. Spin axis
  comes from a new `stylized_spin_axis(axial_tilt)` helper in `gravity.rs`
  (ecliptic-frame, arbitrary azimuth) rather than importing
  `render::orientation`'s real IAU pole data -- deliberately, to avoid a
  physics-layer-depends-on-render-layer dependency inversion; documented as
  an approximation. Real J2 values added to Earth (1.0826e-3), Jupiter
  (0.014736), Saturn (0.016298) in `solar.toml`. New test constructs a
  synthetic oblate-Jupiter + inclined-moon system and confirms the measured
  nodal regression rate matches the analytic formula `dOmega/dt = -1.5 n J2
  (Re/a)^2 cos(i)` to within 10% -- strong validation, not just "a force
  exists." A control test confirms zero node drift with J2 disabled.
  Source recoil is omitted, the same restricted approximation the existing
  GR correction already uses. Since J2 is a real conservative potential
  that `diagnostics::total_energy` doesn't account for, any J2-enabled
  scenario now shows a small (~1e-5%, confirmed via `--check`) spurious
  energy-drift reading -- documented in `integrator.rs`, not silently
  wrong.
- **Radiation pressure + P-R drag** (`gravity::add_radiation_accelerations`,
  one combined function per the research doc's recommendation, matching
  REBOUNDx's own bundling): standard Robertson-1937 vector form, perfect
  absorber assumed. New `Body.luminosity` field, deliberately kept separate
  from any future render-only brightness value (mixing a display-tuned
  number into a real force would be a correctness bug). Not applied to any
  current scenario body -- genuinely negligible for every real body already
  in `solar.toml`, and the stylized belt is deliberately non-gravitating
  and outside `World::bodies` per the belt research. Tested with a
  synthetic low-density test body: confirms measurable secular orbital
  decay (semi-major axis shrinks over 50 orbits) when a luminosity is set,
  and confirms *zero* effect when it isn't (control test).

## Phase 18 Cluster B: CR3BP, Lagrange points, zero-velocity curves (done)

New self-contained module `sim::cr3bp.rs` (deliberately not an extension of
the general N-body integrator -- CR3BP is a different, simplified model).
Documents its sign/scale convention explicitly (`C_J = 2*Omega - v^2`)
since sources disagree on this. L1/L2/L3 solved via Newton's method
(numerical derivative) on the collinear-equilibrium condition; L4/L5 exact
closed form. Real, rigorous tests: L4/L5 verified as genuine equilateral
triangles with the primaries (r1=r2=1 to 1e-9), L1/L2/L3 verified as
genuine equilibria (potential gradient ~0), and the textbook Jacobi-constant
ordering `C_J(L1) > C_J(L2) > C_J(L3) > C_J(L4) = C_J(L5)` confirmed --
none of this depends on trusting an external tabulated number I couldn't
independently re-derive.

Wired to real scenario state with two new commands:
- **`:lagrange <primary> <secondary>`**: solves CR3BP for the pair's actual
  current mass ratio and separation, reports each Lagrange point as a real
  distance from the secondary. Test confirms the real Sun-Earth L1 comes
  out within 10% of the actual ~1.5 million km (where SOHO/DSCOVR really
  sit) -- validates the whole pipeline (real masses -> CR3BP -> real
  units), not just that CR3BP math is self-consistent in isolation.
- **`:zvc <primary> <secondary> <L1-L5>`**: a 61x25 ASCII zero-velocity-curve
  map (accessible `.` / forbidden `#` / bodies `P`/`S`) at that critical
  point's Jacobi constant, reusing the existing plain-text trace panel --
  deliberately skips building new braille/contour rendering machinery for
  this, since the physics (`Cr3bp::is_accessible`) is the part that needed
  rigor and the ASCII grid already reads as a recognizable zero-velocity
  boundary shape (visually spot-checked: a forbidden band opening exactly
  at the L1 neck between the two bodies, as expected).

### Remaining from the Phase 18 research

- Tides (dynamical) -- rated "large" in the research doc, needs an
  architecture decision (does spin become part of `Body`'s integrated
  state?) before starting; deliberately not bundled into Clusters A/B/C.
- JPL Horizons validation -- low urgency; the highest-leverage numbers
  (body orientation constants) were already independently cross-checked
  this session via IAU WGCCRE directly.
