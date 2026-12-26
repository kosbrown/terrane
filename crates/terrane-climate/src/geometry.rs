//! Where the map lies on the Earth (Tempestarium `setGeometry`).
//!
//! The map is a square of `n` x `n` cells. Row 0 is the north edge, column 0 the west edge; the
//! grid y axis points south. The east-west size in km sets the cell size, and the north-south
//! span follows from the same cell size (or from a given latitude range, as in the
//! custom-latitude variant of Tempestarium).

use crate::ClimateError;
use crate::constants::{METRES_PER_DEGREE, REFERENCE_GRID};

/// Smallest grid size.
pub const MIN_GRID: usize = 100;
/// Largest grid size.
pub const MAX_GRID: usize = 400;
/// Default grid size (the Tempestarium grid).
pub const DEFAULT_GRID: usize = REFERENCE_GRID;
/// The map never reaches past this latitude (`setGeometry` keeps it off the poles).
const POLE_MARGIN_DEG: f64 = 85.0;
/// Rows outside the map never reach past this latitude (custom-latitude `latOf`).
const ROW_LATITUDE_LIMIT_DEG: f64 = 89.0;

/// The position and size of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Cells along each side.
    pub n: usize,
    /// East-west size of the map, km.
    pub width_km: f64,
    /// Size of one cell, m (`CELL`).
    pub cell_m: f64,
    /// Latitude of row 0 (`LATN`).
    pub lat_north: f64,
    /// Latitude of row `n - 1` (`LATS`).
    pub lat_south: f64,
    /// Latitude of the map centre (`GEO.lat`).
    pub centre_lat: f64,
    /// Degrees of latitude per metre on the map against the real value; 1 unless a latitude
    /// range was given (`GEO.stretch`).
    pub stretch: f64,
}

impl Geometry {
    /// A map of `n` x `n` cells, `width_km` across, centred on `centre_lat` (moved off the
    /// poles like Tempestarium does).
    pub fn new(n: usize, width_km: f64, centre_lat: f64) -> Result<Self, ClimateError> {
        check_grid(n)?;
        check_width(width_km)?;
        if !(-POLE_MARGIN_DEG..=POLE_MARGIN_DEG).contains(&centre_lat) {
            return Err(ClimateError::Latitude(centre_lat));
        }
        let cell_m = width_km * 1000.0 / n as f64;
        let last = (n - 1) as f64;
        let span = last * cell_m / METRES_PER_DEGREE;
        let centre_row = n as f64 / 2.0 / last;
        let mut top = centre_lat + span * centre_row;
        let bottom = top - span * n as f64 / last;
        if top > POLE_MARGIN_DEG {
            // The source moves the map by the overshoot (not `top = 85`); the bits can differ.
            #[allow(clippy::misrefactored_assign_op)]
            {
                top -= top - POLE_MARGIN_DEG;
            }
        }
        if bottom < -POLE_MARGIN_DEG {
            top += -POLE_MARGIN_DEG - bottom;
        }
        Ok(Self::from_top(
            n, width_km, cell_m, top, span, centre_row, 1.0,
        ))
    }

    /// A map whose north and south edges have the given latitudes (the custom-latitude variant
    /// of Tempestarium); the size in km stays.
    pub fn with_latitude_range(
        n: usize,
        width_km: f64,
        north: f64,
        south: f64,
    ) -> Result<Self, ClimateError> {
        check_grid(n)?;
        check_width(width_km)?;
        let in_range = |v: f64| (-ROW_LATITUDE_LIMIT_DEG..=ROW_LATITUDE_LIMIT_DEG).contains(&v);
        if !(in_range(north) && in_range(south) && north > south) {
            return Err(ClimateError::LatitudeRange { north, south });
        }
        let cell_m = width_km * 1000.0 / n as f64;
        let last = (n - 1) as f64;
        let span = (north - south) * last / n as f64;
        let stretch = span * METRES_PER_DEGREE / (last * cell_m);
        Ok(Self::from_top(
            n,
            width_km,
            cell_m,
            north,
            span,
            n as f64 / 2.0 / last,
            stretch,
        ))
    }

    fn from_top(
        n: usize,
        width_km: f64,
        cell_m: f64,
        top: f64,
        span: f64,
        centre_row: f64,
        stretch: f64,
    ) -> Self {
        Self {
            n,
            width_km,
            cell_m,
            lat_north: top,
            lat_south: top - span,
            centre_lat: top - span * centre_row,
            stretch,
        }
    }

    /// Latitude of a (fractional) row `y` (`latOf`).
    pub fn lat_of(&self, y: f64) -> f64 {
        let lat = self.lat_north - (self.lat_north - self.lat_south) * y / (self.n - 1) as f64;
        lat.clamp(-ROW_LATITUDE_LIMIT_DEG, ROW_LATITUDE_LIMIT_DEG)
    }

    /// The map lies south of the equator: the seasons are the other way round (`SOUTH`).
    pub fn southern(&self) -> bool {
        self.centre_lat < 0.0
    }

    /// Cells of this grid for each cell of the 200-cell Tempestarium grid. Lengths that the
    /// source gives in cells (blur radii, per-cell gradients) are scaled by it, so a finer grid
    /// covers the same part of the map. It is exactly 1 at the default size.
    pub fn grid_scale(&self) -> f64 {
        self.n as f64 / REFERENCE_GRID as f64
    }

    /// A blur radius of `cells_at_200` cells of the Tempestarium grid, on this grid.
    pub fn radius(&self, cells_at_200: usize) -> usize {
        let r = (cells_at_200 as f64 * self.grid_scale()).round();
        (r as usize).max(1)
    }

    /// Cells of the map.
    pub fn cells(&self) -> usize {
        self.n * self.n
    }
}

fn check_grid(n: usize) -> Result<(), ClimateError> {
    if (MIN_GRID..=MAX_GRID).contains(&n) {
        Ok(())
    } else {
        Err(ClimateError::GridSize(n))
    }
}

fn check_width(width_km: f64) -> Result<(), ClimateError> {
    if width_km.is_finite() && width_km > 0.0 {
        Ok(())
    } else {
        Err(ClimateError::Width(width_km))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_map_matches_the_tempestarium_geometry() {
        // Values that the JavaScript model gives for Blightmarch (1560 km, 42 N).
        let g = Geometry::new(200, 1560.0, 42.0).unwrap();
        assert_eq!(g.cell_m, 7800.0);
        assert!((g.lat_north - 49.00682716492993).abs() < 1e-12);
        assert!((g.lat_south - 35.06324110671937).abs() < 1e-12);
        assert!((g.centre_lat - 42.0).abs() < 1e-12);
        assert_eq!(g.stretch, 1.0);
    }

    #[test]
    fn map_is_kept_off_the_pole() {
        let g = Geometry::new(200, 5000.0, 80.0).unwrap();
        assert!(g.lat_north <= 85.0 + 1e-9);
        assert!(g.centre_lat < 80.0);
    }

    #[test]
    fn grid_size_outside_the_range_is_an_error() {
        assert!(matches!(
            Geometry::new(99, 500.0, 0.0),
            Err(ClimateError::GridSize(99))
        ));
        assert!(matches!(
            Geometry::new(401, 500.0, 0.0),
            Err(ClimateError::GridSize(401))
        ));
        assert!(Geometry::new(400, 500.0, 0.0).is_ok());
    }

    #[test]
    fn latitude_range_sets_the_edges() {
        let g = Geometry::with_latitude_range(200, 1000.0, 60.0, 40.0).unwrap();
        assert!((g.lat_of(0.0) - 60.0).abs() < 1e-9);
        assert!(g.stretch > 1.0);
        assert!(Geometry::with_latitude_range(200, 1000.0, 40.0, 60.0).is_err());
    }

    #[test]
    fn radii_scale_with_the_grid() {
        let g = Geometry::new(400, 1000.0, 0.0).unwrap();
        assert_eq!(g.radius(5), 10);
        let g = Geometry::new(100, 1000.0, 0.0).unwrap();
        assert_eq!(g.radius(1), 1);
        assert_eq!(g.radius(3), 2);
    }
}
