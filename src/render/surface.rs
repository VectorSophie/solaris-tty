//! Coarse planet surface identity: sampled at sphere-rasterization time from
//! a pixel's body-fixed latitude/longitude (see `orientation`), never drawn
//! as a screen-space decal. Only bodies with a real basis for detail get one
//! ([`SurfaceModel::Earth`], [`SurfaceModel::Jupiter`]) — everything else
//! stays a plain shaded sphere.

use crossterm::style::Color;

use super::earth_mask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceModel {
    Earth,
    Jupiter,
}

impl SurfaceModel {
    pub fn for_body_name(name: &str) -> Option<Self> {
        match name {
            "Earth" => Some(Self::Earth),
            "Jupiter" => Some(Self::Jupiter),
            _ => None,
        }
    }
}

/// Albedo at a body-fixed (latitude, longitude) in degrees. `jd` is the
/// current Julian Date, needed for Jupiter's drifting GRS longitude.
pub fn albedo(model: SurfaceModel, lat_deg: f64, lon_deg: f64, jd: f64) -> Color {
    match model {
        SurfaceModel::Earth => earth_albedo(lat_deg, lon_deg),
        SurfaceModel::Jupiter => jupiter_albedo(lat_deg, lon_deg, jd),
    }
}

fn earth_albedo(lat_deg: f64, lon_deg: f64) -> Color {
    if lat_deg.abs() > 75.0 {
        return Color::Rgb {
            r: 225,
            g: 230,
            b: 235,
        }; // polar ice
    }
    if earth_mask::is_land(lat_deg, lon_deg) {
        Color::Rgb {
            r: 90,
            g: 120,
            b: 60,
        }
    } else {
        Color::Rgb {
            r: 35,
            g: 70,
            b: 120,
        }
    }
}

/// Great Red Spot: IAU WGCCRE + NASA/Hubble sourced (docs/phase2-research.md)
/// -22 deg planetographic latitude, ~13 deg longitude x 8 deg latitude
/// half-extent. Its longitude is NOT fixed -- it drifts westward in System
/// III -- so this is a stylized drift rate, not a live-ephemeris match.
const GRS_LAT_DEG: f64 = -22.0;
const GRS_LON_AT_EPOCH_DEG: f64 = 30.0; // arbitrary reference, not a live fit
const GRS_DRIFT_DEG_PER_DAY: f64 = -0.3; // westward, order-of-magnitude
const GRS_HALF_LON_DEG: f64 = 13.0;
const GRS_HALF_LAT_DEG: f64 = 8.0;

fn jupiter_albedo(lat_deg: f64, lon_deg: f64, jd: f64) -> Color {
    let grs_lon =
        (GRS_LON_AT_EPOCH_DEG + GRS_DRIFT_DEG_PER_DAY * (jd - 2_451_545.0)).rem_euclid(360.0);
    let dlon = shortest_angle_deg(lon_deg, grs_lon);
    let dlat = lat_deg - GRS_LAT_DEG;
    let in_grs = (dlon / GRS_HALF_LON_DEG).powi(2) + (dlat / GRS_HALF_LAT_DEG).powi(2) <= 1.0;
    if in_grs {
        return Color::Rgb {
            r: 200,
            g: 100,
            b: 70,
        };
    }
    // Broad belts/zones sized roughly to real System III latitude ranges
    // (docs/phase2-research.md): EZ ~ +-6, NEB/SEB ~ 6-17, then alternating
    // bands toward the poles -- not a photorealistic band count.
    let a = lat_deg.abs();
    let dark = if a < 6.0 {
        false // Equatorial Zone: light
    } else if a < 17.0 {
        true // North/South Equatorial Belt: dark
    } else {
        // Alternating tropical/temperate bands every ~12 degrees beyond that.
        (((a - 17.0) / 12.0) as i64) % 2 == 0
    };
    if dark {
        Color::Rgb {
            r: 175,
            g: 120,
            b: 80,
        }
    } else {
        Color::Rgb {
            r: 225,
            g: 195,
            b: 155,
        }
    }
}

/// Signed shortest angular distance `a - b` in degrees, wrapped to (-180,180].
fn shortest_angle_deg(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn africa_is_land_pacific_is_ocean() {
        assert_eq!(
            earth_albedo(0.0, 20.0),
            Color::Rgb {
                r: 90,
                g: 120,
                b: 60
            }
        );
        assert_eq!(
            earth_albedo(0.0, 200.0),
            Color::Rgb {
                r: 35,
                g: 70,
                b: 120
            }
        );
    }

    #[test]
    fn grs_differs_from_an_ordinary_band_at_the_same_latitude() {
        let jd = 2_451_545.0;
        let grs = jupiter_albedo(GRS_LAT_DEG, GRS_LON_AT_EPOCH_DEG, jd);
        let plain_band = jupiter_albedo(GRS_LAT_DEG, GRS_LON_AT_EPOCH_DEG + 90.0, jd);
        assert_ne!(grs, plain_band);
    }

    #[test]
    fn grs_moves_with_longitude_drift_over_time() {
        let lon = GRS_LON_AT_EPOCH_DEG;
        let at_epoch = jupiter_albedo(GRS_LAT_DEG, lon, 2_451_545.0);
        // Far enough later that the drifted spot has left this longitude.
        let much_later = jupiter_albedo(GRS_LAT_DEG, lon, 2_451_545.0 + 400.0);
        assert_ne!(at_epoch, much_later);
    }

    #[test]
    fn bands_vary_with_latitude() {
        let jd = 2_451_545.0;
        let equator = jupiter_albedo(0.0, 0.0, jd);
        let belt = jupiter_albedo(10.0, 0.0, jd);
        assert_ne!(equator, belt);
    }

    #[test]
    fn for_body_name_only_recognizes_earth_and_jupiter() {
        assert_eq!(
            SurfaceModel::for_body_name("Earth"),
            Some(SurfaceModel::Earth)
        );
        assert_eq!(
            SurfaceModel::for_body_name("Jupiter"),
            Some(SurfaceModel::Jupiter)
        );
        assert_eq!(SurfaceModel::for_body_name("Mars"), None);
    }
}
