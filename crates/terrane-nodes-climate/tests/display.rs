//! The viewport shows a viewed climate output with the default display of the datamaps pack
//! (plan 3.16); its gradients must be the map gradients of this pack, so a flat map and the
//! draped `map` colour agree.

use terrane_nodes_climate::maps;
use terrane_pack_datamaps::display::{DISPLAY_OUTPUTS, display_gradient};

const CLIMATE_OUTPUTS: [&str; 11] = [
    "rainfall",
    "rain_mask",
    "precipitation",
    "snowfall",
    "snowfall_mask",
    "snow_water",
    "temperature",
    "wind_speed",
    "humidity",
    "cloud_cover",
    "pressure",
];

#[test]
fn datamaps_display_uses_the_climate_gradients() {
    for id in CLIMATE_OUTPUTS {
        assert!(
            DISPLAY_OUTPUTS.contains(&id),
            "{id} is not listed in datamaps"
        );
        let ours = maps::gradient(id);
        assert!(ours.is_some(), "{id}");
        assert_eq!(display_gradient(id), ours, "{id}");
    }
}
