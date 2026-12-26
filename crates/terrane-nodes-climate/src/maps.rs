//! Map colours of the climate outputs (plan 5.1: "the climate outputs show as map layers with
//! the standard gradients").
//!
//! Each quantity has one gradient. The datamaps pack shows a viewed output of the same id with
//! the same stops (its default display, plan 3.16); a test of this crate keeps the two lists
//! equal. The `map` colour output of the nodes uses fixed value ranges (below), so the same
//! colour means the same climate in every world and every tile.

use terrane_color::{Gradient, GradientLut, GradientStop, Rgba};

/// Entries of the lookup table the map colour samples a gradient through.
const LUT_SIZE: usize = 1024;

/// A quantity the `map` output can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapLayer {
    Rainfall,
    Snowfall,
    Precipitation,
    Temperature,
    WindSpeed,
    Humidity,
    CloudCover,
    Pressure,
}

impl MapLayer {
    /// The output id whose values the layer shows, and whose display gradient it uses.
    pub fn output(self) -> &'static str {
        match self {
            MapLayer::Rainfall => "rainfall",
            MapLayer::Snowfall => "snowfall",
            MapLayer::Precipitation => "precipitation",
            MapLayer::Temperature => "temperature",
            MapLayer::WindSpeed => "wind_speed",
            MapLayer::Humidity => "humidity",
            MapLayer::CloudCover => "cloud_cover",
            MapLayer::Pressure => "pressure",
        }
    }

    /// The layer of a `map` parameter option id.
    pub fn from_id(id: &str) -> Option<MapLayer> {
        Some(match id {
            "rainfall" => MapLayer::Rainfall,
            "snowfall" => MapLayer::Snowfall,
            "precipitation" => MapLayer::Precipitation,
            "temperature" => MapLayer::Temperature,
            "wind_speed" => MapLayer::WindSpeed,
            "humidity" => MapLayer::Humidity,
            "cloud_cover" => MapLayer::CloudCover,
            "pressure" => MapLayer::Pressure,
            _ => return None,
        })
    }
}

/// Temperature range of the map colour, degC (cold end, warm end).
pub const TEMPERATURE_RANGE_C: (f32, f32) = (-30.0, 40.0);
/// Wind speed of the warm end of the map colour, m/s.
pub const WIND_FULL_MS: f32 = 20.0;
/// Precipitation rate of the wet end of the map colour, mm/h.
pub const PRECIPITATION_FULL_MM_H: f32 = 5.0;
/// Pressure range of the map colour, hPa.
pub const PRESSURE_RANGE_HPA: (f32, f32) = (980.0, 1040.0);

/// sRGB hex stops `(pos, "#rrggbb")` of the gradient of a climate output id (`None` for other
/// ids). Own design: dry to wet in earth, green and blue; cold to warm through a pale 0 degC.
pub fn stops(output: &str) -> Option<&'static [(f32, &'static str)]> {
    Some(match output {
        // Rain and the rain mask: dry brown, grass green, wet blue, very wet deep blue.
        "rainfall" | "rain_mask" | "precipitation" => &[
            (0.0, "#5c4630"),
            (0.25, "#c9b26b"),
            (0.5, "#6aa84f"),
            (0.75, "#2f7fb8"),
            (1.0, "#1f2f7a"),
        ],
        // Snowfall and its mask: dark blue-grey to white.
        "snowfall" | "snowfall_mask" | "snow_water" => {
            &[(0.0, "#2b313a"), (0.5, "#8fb3d1"), (1.0, "#f7fbff")]
        }
        // Temperature: deep blue, light blue, pale (0 degC on the map range), orange, red.
        "temperature" => &[
            (0.0, "#2c3e9e"),
            (0.3, "#7fb3d5"),
            (0.43, "#eeeeea"),
            (0.7, "#f2b35b"),
            (1.0, "#b8322a"),
        ],
        // Wind speed: still dark to sea green to pale yellow storms.
        "wind_speed" => &[
            (0.0, "#1d2330"),
            (0.4, "#4f7a8c"),
            (0.7, "#a8d5c2"),
            (1.0, "#f4f1d0"),
        ],
        // Relative humidity: dry tan to damp teal to saturated blue.
        "humidity" => &[(0.0, "#8a6a3a"), (0.5, "#d8cfa8"), (1.0, "#1f5f8a")],
        // Cloud cover: clear sky blue to overcast white.
        "cloud_cover" => &[(0.0, "#2a5b8c"), (0.5, "#9fb3c4"), (1.0, "#f2f2f2")],
        // Pressure: low violet, mid grey, high amber.
        "pressure" => &[(0.0, "#4b2a7a"), (0.5, "#d8d8d8"), (1.0, "#c9822b")],
        _ => return None,
    })
}

/// The gradient of a climate output id.
pub fn gradient(output: &str) -> Option<Gradient> {
    let st = stops(output)?
        .iter()
        .map(|(p, hex)| Rgba::from_hex(hex).map(|c| GradientStop::new(*p, c)))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Gradient::new(st).ok()
}

/// The lookup table of a layer's gradient.
pub fn layer_lut(layer: MapLayer) -> Option<GradientLut> {
    gradient(layer.output()).map(|g| g.lut(LUT_SIZE))
}

/// 0-1 position on the map range of `value` of `layer`. Rain and snow of the Climate node come
/// as their mask values (0-1); the precipitation of Weather State as a rate in mm/h.
pub fn map_position(layer: MapLayer, value: f32) -> f32 {
    let t = match layer {
        MapLayer::Temperature => {
            (value - TEMPERATURE_RANGE_C.0) / (TEMPERATURE_RANGE_C.1 - TEMPERATURE_RANGE_C.0)
        }
        MapLayer::WindSpeed => value / WIND_FULL_MS,
        MapLayer::Precipitation => value / PRECIPITATION_FULL_MM_H,
        MapLayer::Pressure => {
            (value - PRESSURE_RANGE_HPA.0) / (PRESSURE_RANGE_HPA.1 - PRESSURE_RANGE_HPA.0)
        }
        _ => value,
    };
    if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYERS: [MapLayer; 8] = [
        MapLayer::Rainfall,
        MapLayer::Snowfall,
        MapLayer::Precipitation,
        MapLayer::Temperature,
        MapLayer::WindSpeed,
        MapLayer::Humidity,
        MapLayer::CloudCover,
        MapLayer::Pressure,
    ];

    #[test]
    fn every_layer_has_a_gradient_and_round_trips_its_id() {
        for l in LAYERS {
            assert_eq!(MapLayer::from_id(l.output()), Some(l));
            assert!(layer_lut(l).is_some(), "{l:?}");
        }
        assert_eq!(MapLayer::from_id("height"), None);
        assert!(gradient("height").is_none());
    }

    #[test]
    fn map_positions_use_the_fixed_ranges() {
        assert_eq!(map_position(MapLayer::Temperature, -30.0), 0.0);
        assert_eq!(map_position(MapLayer::Temperature, 40.0), 1.0);
        assert!((map_position(MapLayer::Temperature, 0.0) - 0.428_571).abs() < 1e-5);
        assert_eq!(map_position(MapLayer::WindSpeed, 10.0), 0.5);
        assert_eq!(map_position(MapLayer::Pressure, 1010.0), 0.5);
        assert_eq!(map_position(MapLayer::Rainfall, 3.0), 1.0);
        assert_eq!(map_position(MapLayer::Precipitation, 2.5), 0.5);
        assert_eq!(map_position(MapLayer::Humidity, f32::NAN), 0.0);
    }
}
