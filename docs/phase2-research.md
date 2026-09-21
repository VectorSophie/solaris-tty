# Phase 2 Research Log

Scope of this entry: Research Groups A (reference frames / body orientation),
C (Jupiter / GRS), and D (Neptune, brief). Earth land-mask provenance and
terminal-rendering precedent are handled separately.

---

## Reference frame convention (IAU WGCCRE)

- REFERENCE: Archinal, B.A. et al., "Report of the IAU Working Group on
  Cartographic Coordinates and Rotational Elements: 2009", Celestial
  Mechanics and Dynamical Astronomy (2011). PDF:
  https://aa.usno.navy.mil/downloads/reports/Archinaletal2011a.pdf
  (fetched and read directly; later 2015 report exists but revises only a
  handful of minor bodies/asteroids, not Earth or Jupiter's core elements —
  see https://link.springer.com/article/10.1007/s10569-017-9805-5).
- FACT / DESIGN DECISION: A body's orientation is defined by three
  ICRF-equatorial quantities: pole right ascension α0, pole declination δ0,
  and prime-meridian angle W, each generally expressed as a function of `T`
  (Julian centuries of 36525 days from the standard epoch) for α0/δ0, and
  `d` (days from the standard epoch) for W. Standard epoch = JD 2451545.0,
  2000 Jan 1, 12h TDB (J2000.0). The node Q where the body's equator crosses
  the ICRF equator has RA = 90°+α0; the body's equatorial inclination to the
  ICRF equator is 90°−δ0; W is measured eastward along the body's equator
  from Q to the prime meridian. If W increases with time, rotation is
  direct/prograde; decreasing W is retrograde.
- HOW USED: This is **exactly** the `R3(W) · R1(90°−δ0) · R3(90°+α0)`
  matrix chain the dead `orientation.rs` already implemented — that part of
  its structure was correct. What was wrong was the numeric constants (see
  below) and the missing ecliptic→equatorial step (see next entry): pole
  α0/δ0 are ICRF **equatorial** coordinates, not ecliptic. Confirms the
  spec's suspected chain: `simulation ecliptic → J2000 equatorial →
  body-fixed`.
- UNCERTAINTY / APPROXIMATION: none — this is the IAU-recommended
  convention itself, not an approximation.

## Ecliptic → equatorial transform

- REFERENCE: IAU 2006 mean obliquity of the ecliptic at J2000.0, standard
  constant reproduced in the USNO/IAU report above and in any standard
  almanac (Astronomical Almanac).
- FACT / DESIGN DECISION: mean obliquity ε(J2000) = 23.4392911°
  (23°26′21.406″). To go from the simulation's ecliptic frame (sim Z =
  ecliptic north) to the ICRF equatorial frame used by α0/δ0/W, rotate by
  −ε about the ecliptic X-axis (the equinox direction, shared by both
  frames at J2000 to the precision this renderer needs).
- HOW USED: Compose `R_equatorial_from_ecliptic = R1(-ε)` before the body's
  own `R3(W)·R1(90°−δ0)·R3(90°+α0)` when converting a simulation-space
  direction into the body-fixed frame. Full chain: `body_fixed =
  R3(W)·R1(90°−δ0)·R3(90°+α0) · R1(-ε) · ecliptic_vector`.
- UNCERTAINTY / APPROXIMATION: ignores the ~50″/year precession of the
  equinoxes and nutation — both sub-arcminute effects over decades,
  irrelevant at terminal-cell resolution. Treating the J2000 equinox as
  fixed for the life of any scenario is an explicit, acceptable
  approximation for this renderer, not a silent error.

## Earth rotational elements

- REFERENCE: same USNO/IAU WGCCRE 2009 report, Table 1, "Earth" entry.
- FACT / DESIGN DECISION (exact quoted values):
  ```
  α0 = 0.00 − 0.641 T
  δ0 = 90.00 − 0.557 T
  W  = 190.147 + 360.9856235 d
  ```
  (T = Julian centuries from J2000 TDB, d = days from J2000 TDB.) At T=0,
  α0=0°, δ0=90° — trivially true since the ICRF equatorial frame's pole
  *is* (to the precision used here) Earth's own J2000 mean equatorial pole.
  W-dot = 360.9856235°/day is Earth's sidereal rotation rate: 360 /
  360.9856235 × 24 h = 23.93447 h = 23h56m4.09s, the correct sidereal day.
- HOW USED: `EARTH_ORIENTATION` constant: pole_ra=0°, pole_dec=90°,
  prime_meridian_at_epoch=190.147°, rotation_rate=360.9856235°/day,
  epoch_jd=2451545.0.
- UNCERTAINTY / APPROXIMATION: dropping the T-linear polar-drift terms
  (−0.641T on α0, −0.557T on δ0) — over even a 50-year scenario span (T≈0.5)
  that's a ≤0.3° pole wander, invisible at terminal resolution. Treating
  α0/δ0 as constant is an explicit, documented approximation, not an
  oversight.

## Jupiter rotational elements — the dead code's rate was wrong by ~69×

- REFERENCE: same report, Table 1 "Jupiter" entry + footnote (e).
- FACT / DESIGN DECISION (exact quoted values, System III / magnetic-field
  frame — the IAU-recommended body-fixed cartographic frame for Jupiter):
  ```
  α0 = 268.056595 − 0.006499 T + (periodic terms, amplitude < 0.003°)
  δ0 = 64.495303 + 0.002413 T + (periodic terms, amplitude < 0.001°)
  W  = 284.95 + 870.5360000 d          [System III]
  ```
  W-dot = 870.536°/day ⇒ 360/870.536 × 24 h = 9.9257 h = 9h55m32.6s —
  matches Jupiter's well-known ~9h55m rotation period. The dead code's
  `12.557_0` was off by a factor of ~69.3× (870.536/12.557 ≈ 69.32) — not a
  clean unit-conversion mistake, just a wrong number.
- Footnote (e) explicitly distinguishes three Jovian rotation systems:
  **System I** (W_I = 67.1 + 877.900 d) — mean atmospheric rotation of the
  Equatorial Zone; **System II** (W_II = 43.3 + 870.270 d) — mean
  atmospheric rotation everywhere else; **System III** (the one quoted
  above) — rotation of the magnetic field / deep interior, and the one IAU
  recommends as the cartographic body-fixed frame. Bands drift slowly
  relative to System III (that's *why* they're visible as distinct
  features); the GRS drifts faster still (see below).
- HOW USED: `JUPITER_ORIENTATION` constant: pole_ra=268.057°,
  pole_dec=64.495°, prime_meridian_at_epoch=284.95°,
  rotation_rate=870.536°/day, epoch_jd=2451545.0. Use **System III** as the
  body-fixed frame for rendering the disc/bands; the GRS longitude is then
  tracked as an offset that itself drifts against this frame (next entry).
- UNCERTAINTY / APPROXIMATION: dropping the tiny T-linear and periodic
  (Ja..Je) nutation terms on α0/δ0 (amplitudes ≤0.006°) — invisible at
  terminal resolution, same justification as Earth.

## Great Red Spot

- REFERENCE: NASA Science / Hubble GRS coverage
  (https://science.nasa.gov/missions/hubble/nasas-hubble-watches-jupiters-great-red-spot-behave-like-a-stress-ball/),
  Britannica GRS facts (https://www.britannica.com/place/Great-Red-Spot),
  Sky & Telescope / JUPOS System-II transit-time tracking
  (https://skyandtelescope.org/stargazing-and-observing/interactive-stargazing-tools/transit-times-of-jupiters-great-red-spot/).
- FACT / DESIGN DECISION: GRS is centered at planetographic latitude ≈22°S,
  stable for as long as it's been tracked — use **latitude = −22°** as a
  fixed constant. Width ≈16,350 km (shrinking at ~0.194°/yr in longitude
  extent, ~0.048°/yr in latitude per recent studies) — at Jupiter's ~71,500
  km equatorial radius that's roughly 13° of longitude and ~8° of latitude
  as a coarse ellipse half-extent; use those as fixed angular half-widths
  for a coarse renderer rather than chasing the shrink rate.
- Longitude is **not fixed** even in System III: drift rate has increased
  from ~0.26°/day (1980s) to ~0.36°/day westward (current), i.e. roughly
  100–130°/year — meaning a hardcoded "current" longitude constant would be
  visibly stale within a year or two of the value being looked up.
- HOW USED: model the GRS as an ellipse test in body-fixed (System III)
  latitude/longitude: fixed latitude −22°, fixed angular half-extents
  (~13°×8°), and a **separately tracked longitude that drifts relative to
  System III** rather than a hardcoded absolute longitude — documented in
  code as a stylized/approximate drift rate (pick something in the
  0.26–0.36°/day band), not a claim of tracking the real 2026 GRS position.
  This satisfies the spec's "do not encode an exact contemporary GRS
  longitude" instruction while still making the GRS visibly rotate with the
  planet and slowly creep relative to the bands — the pedagogically
  important behavior (differential/anomalous rotation vs. the bulk bands).
- UNCERTAINTY / APPROXIMATION: the specific numeric drift rate chosen is a
  stylized mid-range value from observed history, not a live ephemeris — to
  be labeled as such in a code comment, per spec Phase 7's explicit warning
  against implying System-III-exact tracking.

## Jupiter belt/zone structure

- REFERENCE: arXiv giant-planet-atmospheres reviews and standard
  belt/zone nomenclature summarized via NASA/observing-guide sources
  found in this search pass (Sky & Telescope, skyatnightmagazine); belt
  latitude ranges cross-checked against the atmospheric-dynamics
  literature turned up (arXiv:1707.03343, "Jupiter's North Equatorial Belt
  and Jet, I").
- FACT / DESIGN DECISION: broad structure suitable for a coarse terminal
  model — alternating light zones and dark belts parallel to the equator:
  Equatorial Zone (EZ, roughly ±6°) bounded by North Equatorial Belt (NEB,
  ~6–15°N) and South Equatorial Belt (SEB, ~6–17°S), then North/South
  Tropical Zones outside those, then a tighter alternating series of
  temperate belts/zones toward the poles. For a coarse render, a handful
  (5–7) of alternating latitude bands with the EZ/NEB/SEB roughly matching
  the ranges above is enough to look structurally correct without claiming
  photorealistic band placement.
- HOW USED: replaces the dead code's naive `latitude / 30°` modulo-3 band
  index with bands sized to roughly match the real EZ/NEB/SEB extents.
- UNCERTAINTY / APPROXIMATION: real belt latitudes shift by a few degrees
  over years (e.g. NEB expansion/contraction cycles documented in the
  arXiv sources above) — this renderer uses fixed representative latitude
  bands, explicitly stylized/approximate, not a live atmospheric model.

## Neptune dark spots — transient, not permanent geography

- REFERENCE: NASA Science/Hubble coverage of Neptune's dark spots
  (https://science.nasa.gov/missions/hubble/hubble-discovers-new-dark-spot-on-neptune/,
  https://science.nasa.gov/missions/hubble/dark-storm-on-neptune-reverses-direction-possibly-shedding-a-fragment/).
- FACT / DESIGN DECISION: Voyager 2's 1989 Great Dark Spot had vanished by
  the time Hubble looked in 1994. Since then Hubble has observed at least
  four more transient dark vortices appear and dissipate (one reversing
  direction and possibly shedding a fragment), in both hemispheres.
  Neptune spends "somewhat more than half its time" with *some* dark spot
  present, but never the same one, never at a fixed longitude, and not
  reliably present at all.
- HOW USED: **do not implement a permanent Neptune vortex feature.** If
  Neptune gets any atmospheric decoration at all (Phase 8, low priority
  per the spec), it should be explicitly stylized/randomized-per-scenario
  rather than a fixed "the Great Dark Spot lives at longitude X" feature —
  or simply deferred, since a transient feature is a poor fit for a
  deterministic renderer without a documented stochastic model.
- UNCERTAINTY / APPROXIMATION: none needed — this entry's only purpose is
  to rule out a mistake (encoding 1989's storm as permanent), and the
  research confirms that would be wrong.
