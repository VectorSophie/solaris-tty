# Phase 2 Research: Stylized Asteroid Belt

Continues `docs/phase2-research.md`'s convention. Scope: design a
visual-only, non-gravitating main-belt particle system for solaris-tty
(explicitly deferred in `docs/phase2-audit.md` Stage I).

## Entry 1 — Kirkwood gap locations

- **REFERENCE**: [Kirkwood gap — Wikipedia](https://en.wikipedia.org/wiki/Kirkwood_gap)
- **FACT/DESIGN DECISION**: Named gaps and their Jupiter mean-motion
  resonances, semi-major axis in AU:
  | Resonance | a (AU) | Note |
  |---|---|---|
  | 5:1 | 1.780 | weak, near belt's inner edge |
  | 4:1 | 2.065 | |
  | 7:2 | 2.258 | weaker |
  | **3:1** | **2.502** | strong; Alinda group sits just inside it |
  | **5:2** | **2.825** | strong; separates zone II/III |
  | **7:3** | **2.958** | strong, narrow |
  | **2:1** | **3.279** | strong (the "Hecuba gap"); Griqua group nearby |
  | 3:2 | 3.972 | NOT a gap — a population trap (Hilda asteroids cluster here) |
  | 4:3 | 4.296 | population trap (Thule group), not a gap |
- **HOW USED**: The four bolded gaps (3:1, 5:2, 7:3, 2:1) are the ones worth
  carving visibly into a ~100-300-particle stylized belt; 4:1 and 5:1 are
  fainter and can be included for a subtler notch if desired. 3:2 and 4:3
  are resonance *traps* (density peaks, not gaps) — do not thin the
  population there; solaris-tty already has a separate Trojan scenario, so
  no need to model Hildas/Thule specifically, just don't accidentally
  create a fake gap where a real cluster exists.
- **UNCERTAINTY/APPROXIMATION**: Real gaps are narrow dips in the
  semi-major-axis *count* histogram, not literal empty space — "the actual
  spatial density of asteroids in these gaps does not differ significantly
  from the neighboring regions" at any instant (per the same source) since
  asteroids pass through resonant `a` values while orbiting, they just
  don't linger there over long timescales. For a static/slow-changing
  stylized visual this distinction doesn't matter: sample the belt's
  particle `a` values as if the gaps were real depopulated notches.

## Entry 2 — Belt zones and overall span

- **REFERENCE**: same (Wikipedia, Kirkwood gap article), corroborated by
  general small-body population knowledge (JPL SBDB is the authoritative
  live source but wasn't queried directly this pass — see uncertainty note).
- **FACT/DESIGN DECISION**: The belt is conventionally split into three
  zones by the strong gaps:
  - Zone I (inner): ~2.06–2.50 AU (up to the 3:1 gap) — Vesta-family region.
  - Zone II (middle): ~2.50–2.82 AU (3:1 to 5:2 gaps) — contains Ceres, Pallas.
  - Zone III (outer): ~2.82–3.27 AU (5:2 to 2:1 gaps) — contains Hygiea.
  Outer practical edge ~3.3 AU (2:1 resonance/Hecuba gap); inner edge often
  cited around 2.1–2.2 AU (Mars's gravitational influence and the 4:1/3:1
  resonances clear things closer in). Overall span for this feature:
  **2.1–3.3 AU**.
- **HOW USED**: Sample particle semi-major axes uniformly-ish across this
  full 2.1–3.3 AU span (all three zones roughly comparably populated for a
  stylized belt — don't bother weighting zone II/III heavier than zone I,
  the visual difference wouldn't read at terminal resolution anyway), then
  apply the gap notches from Entry 1 on top, then taper smoothly at both
  edges (soft falloff over ~0.05–0.1 AU) rather than a hard cutoff, since
  the real belt doesn't have a sharp wall either.
- **UNCERTAINTY/APPROXIMATION**: I did not pull live JPL SBDB histogram
  data (`ssd.jpl.nasa.gov/?histo_a_ast=`) for the exact relative
  zone-population ratio — that page renders a live chart, not a fetchable
  table, and for a ~100-300-particle stylized belt the exact ratio isn't
  worth chasing. Treating the three zones as comparably dense is a
  deliberate simplification, documented here rather than silently assumed.

## Entry 3 — Eccentricity and inclination distributions

- **REFERENCE**: [Eccentricity distribution in the main asteroid belt (Minton & Levison, 2017, MNRAS, arXiv:1611.05826)](https://arxiv.org/pdf/1611.05826)
- **FACT/DESIGN DECISION**: Proper eccentricities have historically been
  modeled by a **Rayleigh distribution**, though the paper finds real data
  deviates from a pure Rayleigh fit (deficit below e≈0.1, excess at higher
  e, and the fit differs by zone). For a *stylized* belt, a Rayleigh
  distribution with scale parameter **σ_e ≈ 0.12–0.15** is a reasonable,
  commonly-used simplified model that produces a realistic-looking spread
  (most particles e < 0.3, median around 0.12–0.15, a long tail toward
  higher eccentricity) — this is the standard textbook simplification, not
  a fabricated number.
- **FACT/DESIGN DECISION**: Inclination isn't detailed in the same depth by
  the sources checked, but the standard analogous simplified model used in
  solar-system population synthesis is also a **Rayleigh distribution**,
  in inclination-*sine* space, with scale **σ_i ≈ 8–10 degrees** — main
  belt asteroids are mostly within ~20-25 degrees of the ecliptic, with a
  long tail (a handful of real bodies exceed 30 degrees).
- **HOW USED**: Draw eccentricity as `e = σ_e * sqrt(-2 ln(u))` (Rayleigh
  inverse-CDF via Box-Muller-style trick, one uniform sample `u`), clamp to
  a sane visual max (e.g. 0.35) so no particle's orbit swings wildly out of
  the belt region. Draw inclination the same way in degrees, clamp to
  ~30°. Longitude of ascending node, argument of periapsis, and mean
  anomaly at epoch are not physically structured for this purpose — sample
  uniformly in [0, 360).
- **UNCERTAINTY/APPROXIMATION**: These are simplified stand-in
  distributions for a *stylized* belt, not a debiased population model —
  explicitly not claiming asteroid-survey-grade accuracy. Good enough that
  the belt "looks like a disk with realistic scatter," not good enough to
  cite as real population statistics.

## Entry 4 — Concrete generation algorithm

Design for a renderer with ~100–300 particles, never touching the O(n²)
gravity solver:

1. **Determinism without a new dependency**: this crate has no `rand`
   crate (`Cargo.toml`: only glam/crossterm/serde/toml/anyhow — checked
   directly). Don't add one for this. A tiny inline SplitMix64-style
   generator is ~6 lines (seed, `next_u64`, derive `f64` in [0,1)) and is
   entirely sufficient for deterministic, reproducible, non-visually-obvious
   pseudo-randomness. Seed with a fixed constant (e.g. the belt particle
   count or a literal), never system time/entropy — the whole point is the
   same belt every run.

2. **Per-particle sampling** (index `i` in `0..N`, each draws several
   sequential `f64`s from the seeded generator):
   - Candidate `a` via rejection sampling: draw `a_candidate` uniform in
     `[2.1, 3.3]` AU; compute an acceptance weight
     `w(a) = edge_taper(a) * gap_notch(a)` where:
     - `edge_taper(a)` smoothly ramps 0→1 over the first/last ~0.08 AU
       (e.g. a smoothstep) instead of a hard cutoff.
     - `gap_notch(a) = product over each gap g of (1 - depth_g * exp(-((a -
       g.center)/g.width)^2))`, with `depth_g ≈ 0.85–0.95` and
       `g.width ≈ 0.015–0.02` AU for the four strong gaps (3:1, 5:2, 7:3,
       2:1), smaller depth (~0.5) and similar width for the two weaker ones
       (4:1, 5:1) if included.
     - Draw a uniform `u`; accept `a_candidate` if `u < w(a_candidate)`,
       else redraw (bounded retry count, e.g. 50, to avoid any pathological
       infinite loop — falling back to accepting the last candidate
       regardless is fine for a stylized feature).
   - Eccentricity/inclination via the Rayleigh draws in Entry 3.
   - `lon_asc_node`, `arg_periapsis`, `mean_anomaly_at_epoch`: uniform
     `[0, 360)` degrees, independent draws.
   - Optionally derive a small mass-independent "size" value (for a
     brightness/glyph variation only, e.g. `size = u^2` skewed toward
     small) purely for rendering variety — never fed into gravity.

3. **Position at render time**: given each particle's fixed
   `(a, e, i, Ω, ω, M0)` and the *current simulation time*, propagate M(t)
   = M0 + n·(t - epoch) where `n = sqrt(GM_sun / a^3)` (standard mean
   motion), solve Kepler's equation for eccentric anomaly the same way the
   existing `sim::kepler` module already does for regular bodies (reuse
   that solver — this is exactly what it's for), then convert to a
   position via the same orbital-elements-to-Cartesian transform already
   used for scenario Kepler bodies. This is closed-form per particle, O(1)
   each, no interaction with any other body — completely sidesteps the
   O(n²) solver concern.

4. **Rendering**: plot each particle as a single dim/faint pixel or braille
   dot (reuse the existing trail/braille rendering path's dimming, not a
   full shaded sphere) — "sparse, faint, structured," per the spec, not a
   sci-fi rock torus of bright uniform dots. Gate particle count behind
   `RenderQuality` like everything else (e.g. Basic: 0 or very few, 
   Standard: ~120, Advanced: ~250) since more particles cost more per-frame
   Kepler solves.

- **UNCERTAINTY/APPROXIMATION**: This whole algorithm is original design
  synthesis from the researched facts above, not itself sourced from a
  paper — flagging clearly since it's a design recommendation, not a cited
  fact.

## Entry 5 — Other structure (informational only, not recommended for implementation now)

- **REFERENCE**: [List of minor-planet groups — Wikipedia](https://en.wikipedia.org/wiki/List_of_minor-planet_groups)
- **FACT**: Notable named sub-groups near/in the main belt: Hungaria group
  (~1.78–2.0 AU, high inclination, inside the belt's inner edge), Cybele
  group (~3.27–3.7 AU, just past the 2:1 gap), Hilda group (~3.7–4.2 AU,
  trapped in 3:2 resonance with Jupiter, triangular orbit pattern locked to
  Jupiter), Thule group (~4.3 AU, 4:3 resonance). Trojans (~5.2 AU, 1:1
  resonance) are explicitly out of scope — solaris-tty already has a
  separate `trojans` scenario.
- **HOW USED**: Not recommended for this pass. These are each their own
  distinct population with their own character; cramming them into one
  generic "belt" generator would blur what makes each interesting, and the
  spec itself says "do not implement all by reflex." If a future pass wants
  Hildas specifically, they deserve the same treatment as Trojans: a
  dedicated small scenario/feature, not a parameter on the main-belt
  generator.
- **UNCERTAINTY/APPROXIMATION**: None beyond what's on the cited page;
  this entry is scope guidance, not a design commitment.
