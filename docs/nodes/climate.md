# Pack climate (N21b)

The climate and the weather of the terrain. Both nodes run the climate kernel
`terrane-climate` (package N21a), a port of the Tempestarium weather model (the user's own
model, repository kosbrown/Tempestarium): sun and heat, wind with lows and highs, water
vapour, clouds, rain and snow, soil water and snow cover, in steps of 30 minutes on a square
grid. The climate of each latitude comes from ERA5 tables.

**Data attribution.** Contains modified Copernicus Climate Change Service information
(ERA5, 1990 to 2019). Neither the European Commission nor ECMWF is responsible for any use
that may be made of the Copernicus information or data it contains.

**Limits.** This is a worldbuilding model on a coarse grid, not a forecast and not a full
climate model. Ocean currents and tides are not in it yet (package N21c). A terrain under
200 km wide is read as 200 km wide (the smallest Tempestarium map, as the Tempestarium export
does). Near high mountains, the rain can be much too high. The model is made for maps of 200 to 5000 km; on much smaller cells steep terrain made its slope
terms run away (seasonal means of 30 to 135 degC on rough worlds of 2 to 16 km). The default
Terrane world is 16.4 km wide; make the world larger (Project settings) for a climate that
changes across the map.

**Where it runs.** On the CPU only, multithreaded. Results do not depend on the thread count
(bit-equal for 1, 2, 4 and 7 threads) or on the tiling (bit-equal tiles).

| Node | Type id | Locality | Inputs | Outputs |
|---|---|---|---|---|
| Climate | `climate.climate` | Global {256, 1024, 1024} | height, opt water (mask) | height (pass-through), rainfall, snowfall, temperature, wind speed, wind direction (scalars), humidity, cloud cover, rain mask, snowfall mask (masks), map (colour) |
| Weather State | `climate.weather_state` | Global {256, 1024, 1024} | height, opt water (mask) | height (pass-through), temperature, precipitation, wind speed, wind direction, pressure, snow on the ground (scalars), humidity, cloud cover (masks), map (colour) |

**The climate grid.** The model runs on a square grid of `Grid size` cells along each side
(100 to 400, default 100) over the longer side of the world, centred on the world. The grid does
not change with the resolution of the request or of the simulation, so the climate is the same
in a preview and in a 256K build, and a tiled build has no seams. Each output pixel takes the
4 x 4 nearest cells with cubic B-spline weights (smooth, and never outside the range of the
cells). A world that is not square gets open sea outside its edges, as Tempestarium does with
the space outside an image.

**Same climate in preview and build.** The height is read into the grid from the simulation
resolution S of the node (at most 1024, default 1024; the preview simulates at 1024 by
default). The model is chaotic: another S gives slightly other cell heights, and so other lows
and showers in the details (the seasonal means change a little; one moment of Weather State can
change much). With the defaults, the preview and every build of 1024 px or more read the same
heights and give the same climate.

**Height.** Both nodes pass their `height` input through to their `height` output, so they
can sit in a chain; bypass keeps the terrain.

**How the terrain is read.** Each cell takes the mean height of 4 x 4 samples of the height
input. A cell at or below the world's sea level is water; so is a cell where the optional
`water` mask is above one half (lakes on land). Water joined to the edge of the map, or larger
than 1.5 % of the map, is sea; other water is a lake. The sea gets a shelf that falls to deep
ocean about 170 km from the coast. Land and lakes keep their real height above the sea.

**Run time.** One model year (Climate) is 1873 steps; the weather of one moment (Weather
State) is 96 steps. Measured on the 4-core development machine with 4 threads, under load from
other work: Climate about 8 s at grid 100 and about 25 s at grid 200 (four times the cells);
Weather State about 0.5 s at grid 100. The time does not depend on the size of the terrain.
Changing any parameter of a node runs the model again (the season and the map too); the result
is cached, so changes of other nodes downstream do not.

## Climate

<!-- example: climate.climate -->
![Climate example](examples/climate.climate.png)

*Example (`assets/examples/climate.climate.terrane`): The Map output (rainfall of the whole year) of a 400 km island: dry sea, wet mountains.*
<!-- /example -->

The climate of one season, or of the whole year: rain and snow totals, the mean temperature,
wind, humidity and clouds. Air flows over the terrain; it rises, cools and rains on the windward
side of mountains and leaves a dry rain shadow behind them. High ground is colder; the sea keeps
the coast mild.

On a small, round island the rain shadow is weak: most rain falls on the high ground, and the
windward half gets about 10 % more than the lee half (400 km world, island 260 km wide, grid
100). Long mountain ranges across the wind and a larger grid give a clearer rain shadow.

- **Season** (Season): Spring, Summer, Autumn, Winter, or Whole year (default). Seasons are
  local: south of the equator, summer is December to February. Totals are for the full season
  (or year).
- **Latitude** (Place): latitude of the centre of the world, -85 to 85 degrees (default 45).
- **Grid size** (Place): cells of the climate grid along each side, 100 to 400 (default 100).
  The Tempestarium grid is 200. More cells give more detail and take longer: the time grows with
  the number of cells.
- **Wind** (Wind): *Auto* (default) uses the real prevailing winds of the latitude and season
  (ERA5); *Set direction* turns the prevailing wind to one direction.
- **Wind from** (Wind, shown with Set direction): direction the wind comes from, degrees
  clockwise from north (default 270, a west wind).
- **Prevailing wind** (Wind): strength of the prevailing wind, 0.3 to 1.8 (default 1).
- **Seed** (Wind): changes the series of lows and highs that cross the map, and with it the amount
  of rain in the year.
- **Full rain** (Masks): precipitation in a year, in mm, that gives a full rain mask (default
  2000 mm). A season counts four times (a year of that season).
- **Full snowfall** (Masks): snowfall in a year, in mm of water, that gives a full snowfall mask
  (default 500 mm). A season counts four times.
- **Map** (Map): the quantity the `map` output shows in colour: Rainfall (default), Snowfall,
  Temperature, Wind speed, Humidity or Cloud cover.

Outputs:

| Output | Kind | Unit | Content |
|---|---|---|---|
| `rainfall` | Scalar | mm | Rain (precipitation that falls as liquid) in the season or year |
| `snowfall` | Scalar | mm of water | Snowfall in the season or year |
| `temperature` | Scalar | degC | Mean air temperature near the ground |
| `wind_speed` | Scalar | m/s | Mean wind speed |
| `wind_direction` | Scalar | degrees | Direction the mean wind comes from, clockwise from north (0-360) |
| `humidity` | Mask | 0-1 | Mean relative humidity |
| `cloud_cover` | Mask | 0-1 | Mean cloud cover |
| `rain_mask` | Mask | 0-1 | Precipitation (rain and snow) of a year over Full rain |
| `snowfall_mask` | Mask | 0-1 | Snowfall of a year over Full snowfall |
| `map` | Colour | | The Map quantity with its gradient (below) |

Statistics: `land_share` (share of the grid that is land or lake), `wind_from_deg` (direction
of the mean wind over the map, degrees clockwise from north), `land_temperature_c`,
`land_rain_mask`, `land_snowfall_mask` (means over land).

How it is computed: `prepare` reads the terrain into the grid, then runs one model year of the
kernel (`terrane_climate::run_year`: 48 steps of spin-up from late November, then 1825 steps of
30 minutes, sampled every 6 steps). Tempestarium compresses the year: a step is 30 minutes of
the day cycle but a fifth of a calendar day; totals are scaled to a full season. The comparison
of the kernel with the JavaScript model is in `docs/dev/handoff/N21a.md`.

<!-- guide-tips -->
Tips:

- Make the world at least 200 km wide.
- Connect Rain mask to Rain of Hydraulic Erosion.
- Connect Snowfall mask to Snowfall of Snow Cover.
- Map sets the quantity that the Map output shows in color.
<!-- /guide-tips -->

## Weather State

<!-- example: climate.weather_state -->
![Weather State example](examples/climate.weather_state.png)

*Example (`assets/examples/climate.weather_state.terrane`): The Map output (cloud cover) of a 400 km island at two in the afternoon on a summer day.*
<!-- /example -->

The weather of one moment: the temperature, rain or snow, wind, humidity, clouds and pressure at
a day and time of a season. Use it for a picture of a stormy day, a foggy morning or a snowy
night; use Climate for the long-term climate that shapes the land.

- **Season** (Moment): Spring, Summer (default), Autumn or Winter (local seasons, as Climate).
- **Day** (Moment): day of the season, from 1 (default 15). A day after the end of the season is
  its last day.
- **Time of day** (Moment): local time in hours, 0 to 24 (default 14).
- **Latitude**, **Grid size** (Place); **Wind**, **Wind from**, **Prevailing wind**, **Seed**
  (Wind): as in Climate. The seed changes which lows and highs cross the map, so another seed
  gives other weather on the same day.
- **Map** (Map): Precipitation, Temperature, Wind speed, Humidity, Cloud cover (default) or
  Pressure.

Outputs: `temperature` (degC), `precipitation` (rate, mm per hour), `wind_speed` (m/s),
`wind_direction` (degrees, as Climate), `humidity` and `cloud_cover` (masks), `pressure`
(sea-level pressure, hPa), `snow_water` (snow on the ground, mm of water) and `map` (colour).
Statistics as Climate.

How it is computed: the model clock is set two model days (96 steps) before the moment, the
state is put in balance with the climate of that date, and the model runs the 96 steps. Because
the year is compressed, the date moves by about 19 days during the 96 steps while the clock
runs 48 hours.

<!-- guide-tips -->
Tips:

- Make the world at least 200 km wide.
- Season, Day and Time of day set the moment.
- Change Seed to get other weather on the same day.
<!-- /guide-tips -->

## Map colours

The `map` output of each node colours one quantity on fixed ranges, so the same colour means the
same climate in every world. View the `map` output (or an Output fed by it) with the Color layer
on: the viewport drapes it on the terrain (viewport layers, M4). When you view one of the scalar
or mask outputs directly, the viewport shows it as a flat map with the same gradient over the
output's own range (the default display of data maps, plan 3.16).

| Quantity | Gradient | Map range |
|---|---|---|
| Rainfall, rain mask, precipitation | dry brown, sand, green, blue, deep blue | rain mask 0-1 (Climate); 0-5 mm/h (Weather State) |
| Snowfall, snowfall mask, snow on the ground | dark blue-grey to white | snowfall mask 0-1 |
| Temperature | deep blue, light blue, pale (0 degC), orange, red | -30 to 40 degC |
| Wind speed | dark, sea green, pale yellow | 0-20 m/s |
| Humidity | dry tan, pale, blue | 0-1 |
| Cloud cover | sky blue to white | 0-1 |
| Pressure | violet (low), grey, amber (high) | 980-1040 hPa |

## Wiring the climate into other nodes

The climate drives the shaping and the cover of the terrain through mask inputs that the other
nodes already have. Connect the Climate node to the same height as the node it drives, or to
the height before it (the climate grid is coarse, so small changes of the height do not change
it). None of these nodes changes its result when nothing is connected, so old projects stay
as they were.

| Climate output | Into | Input | Effect |
|---|---|---|---|
| `rain_mask` | Hydraulic Erosion (erosion) | `rain` | More rain where the climate is wet: more water, deeper valleys and larger rivers on the windward side; a dry rain shadow erodes less. |
| `snowfall_mask` | Snow Cover (aeolian) | `snowfall` | Snow falls where the climate brings snow: the snowfall mask is high where it is cold and wet, so temperature and snowfall both count. Set Snow line low (for example 0 m), so that the climate, not the height alone, decides where snow lies. |
| `snowfall_mask` | Ice Flow (ice) | `accumulation` | Glaciers grow where snow falls; the mask scales the accumulation of each cell. |
| `rain_mask` | Habitat Layers and Plant Cover (life) | `wetness` | Plants follow the rain: dense on the wet side, sparse in the rain shadow. In place of the simple climate guess from height. |
| `snowfall_mask` | Habitat Layers and Plant Cover (life) | `snow` | Plants stay off land with much snow, so the cold of the climate limits them too. |
| statistic `wind_from_deg` | Wind Sand (aeolian) | parameter Wind from | Wind Sand takes one wind direction for the whole map. Read `wind_from_deg` in the node's statistics (inspector) and type it into Wind from of Wind Sand, so the dunes face the climate's wind. The `wind_direction` output shows how much the direction changes over the map. |

The template "Island with climate" (`assets/templates/island-with-climate.terrane`) wires the
rain mask into Hydraulic Erosion and the snowfall mask into Snow Cover on a 200 km island.

## Example graphs

