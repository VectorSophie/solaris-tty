#!/usr/bin/env python3
"""Rasterize Natural Earth 1:110m land polygons into a packed bitmap for
src/render/earth_mask.rs. Regenerate with:

    python3 tools/gen_earth_mask.py path/to/ne_110m_land.geojson

Source: https://github.com/nvkelso/natural-earth-vector (public domain).
Grid: 180 cols (longitude, 2 deg/cell, 0..360 east-positive) x 90 rows
(latitude, 2 deg/cell, -90..90), cell centers offset by half a cell.
"""
import json
import sys

COLS, ROWS = 180, 90


def point_in_ring(x, y, ring):
    inside = False
    n = len(ring)
    x1, y1 = ring[0]
    for i in range(1, n + 1):
        x2, y2 = ring[i % n]
        if ((y1 > y) != (y2 > y)) and (
            x < (x2 - x1) * (y - y1) / (y2 - y1) + x1
        ):
            inside = not inside
        x1, y1 = x2, y2
    return inside


def point_in_polygon_geom(lon, lat, geom):
    # lon here is in -180..180 to match the geojson coordinates.
    def in_polygon(coords):
        # coords[0] = outer ring, coords[1:] = holes
        if not point_in_ring(lon, lat, coords[0]):
            return False
        for hole in coords[1:]:
            if point_in_ring(lon, lat, hole):
                return False
        return True

    if geom["type"] == "Polygon":
        return in_polygon(geom["coordinates"])
    elif geom["type"] == "MultiPolygon":
        return any(in_polygon(poly) for poly in geom["coordinates"])
    return False


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "ne_110m_land.geojson"
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    geoms = [feat["geometry"] for feat in data["features"]]

    bits = [[False] * COLS for _ in range(ROWS)]
    land_count = 0
    for row in range(ROWS):
        lat = -90.0 + (row + 0.5) * (180.0 / ROWS)
        for col in range(COLS):
            lon_0_360 = (col + 0.5) * (360.0 / COLS)
            lon_geojson = lon_0_360 if lon_0_360 <= 180.0 else lon_0_360 - 360.0
            is_land = any(point_in_polygon_geom(lon_geojson, lat, g) for g in geoms)
            bits[row][col] = is_land
            if is_land:
                land_count += 1

    frac = land_count / (COLS * ROWS)
    print(f"land fraction: {frac:.3f} ({land_count}/{COLS * ROWS} cells)", file=sys.stderr)

    # Spot checks (lon given in 0..360 east-positive, matching earth_mask.rs).
    checks = [
        ("central Africa", 0.0, 20.0, True),
        ("mid-Pacific", 0.0, 200.0, False),   # 200 deg E == -160 deg
        ("mid-Atlantic", 0.0, 340.0, False),  # 340 deg E == -20 deg
        ("central Australia", -25.0, 135.0, True),
    ]
    for name, lat, lon, expect in checks:
        row = int((lat + 90.0) / (180.0 / ROWS))
        col = int(lon / (360.0 / COLS))
        row = min(max(row, 0), ROWS - 1)
        col = min(max(col, 0), COLS - 1)
        got = bits[row][col]
        status = "OK" if got == expect else "MISMATCH"
        print(f"  {name}: lat={lat} lon={lon} -> land={got} (expected {expect}) [{status}]", file=sys.stderr)

    # Pack row-major, MSB-first, into bytes.
    total_bits = ROWS * COLS
    packed = bytearray((total_bits + 7) // 8)
    idx = 0
    for row in range(ROWS):
        for col in range(COLS):
            if bits[row][col]:
                packed[idx // 8] |= 0x80 >> (idx % 8)
            idx += 1

    hex_bytes = ", ".join(f"0x{b:02x}" for b in packed)
    n = len(packed)

    rust = f"""//! Coarse Earth land/ocean mask, derived from Natural Earth 1:110m land
//! polygons (public domain, https://github.com/nvkelso/natural-earth-vector).
//! Regenerate with `python3 tools/gen_earth_mask.py <geojson>`.
//!
//! Grid: {COLS} columns x {ROWS} rows, 2-degree equirectangular cells.
//! Longitude convention: 0..360, east-positive (cell 0 spans 0-2 deg E).
//! Latitude: -90..90 (row 0 is the south pole row).

pub const EARTH_MASK_COLS: usize = {COLS};
pub const EARTH_MASK_ROWS: usize = {ROWS};

#[rustfmt::skip]
pub const EARTH_MASK: [u8; {n}] = [{hex_bytes}];

/// True if the given planetographic (latitude, longitude) falls on land.
/// `lat_deg` in -90..90, `lon_deg` in 0..360 (east-positive; values outside
/// that range are wrapped/clamped).
pub fn is_land(lat_deg: f64, lon_deg: f64) -> bool {{
    let lat = lat_deg.clamp(-90.0, 90.0);
    let lon = lon_deg.rem_euclid(360.0);
    let row = (((lat + 90.0) / 180.0) * EARTH_MASK_ROWS as f64) as usize;
    let col = ((lon / 360.0) * EARTH_MASK_COLS as f64) as usize;
    let row = row.min(EARTH_MASK_ROWS - 1);
    let col = col.min(EARTH_MASK_COLS - 1);
    let idx = row * EARTH_MASK_COLS + col;
    (EARTH_MASK[idx / 8] & (0x80 >> (idx % 8))) != 0
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn central_africa_is_land() {{
        assert!(is_land(0.0, 20.0));
    }}

    #[test]
    fn mid_pacific_is_ocean() {{
        assert!(!is_land(0.0, 200.0));
    }}

    #[test]
    fn mid_atlantic_is_ocean() {{
        assert!(!is_land(0.0, 340.0));
    }}

    #[test]
    fn central_australia_is_land() {{
        assert!(is_land(-25.0, 135.0));
    }}

    #[test]
    fn land_fraction_is_roughly_earth_like() {{
        let total = EARTH_MASK_COLS * EARTH_MASK_ROWS;
        let land: usize = (0..total)
            .filter(|&idx| (EARTH_MASK[idx / 8] & (0x80 >> (idx % 8))) != 0)
            .count();
        let frac = land as f64 / total as f64;
        assert!((0.15..0.45).contains(&frac), "land fraction {{frac}} out of range");
    }}
}}
"""
    out_path = "src/render/earth_mask.rs"
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(rust)
    print(f"wrote {out_path} ({n} packed bytes, {frac:.1%} land)", file=sys.stderr)


if __name__ == "__main__":
    main()
