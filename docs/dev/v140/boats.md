# 1.4.x Storm Glass: boats follow the wind and the currents

The owner decided this on 2026-12-31: Boat Routes uses the weather and the currents of Tempestarium
to find its ways. It comes with the Tempestarium update. In 1.2.7, a boat takes the shortest easy
way on calm water.

## What is there now

| Part | State |
|---|---|
| Wind speed and Wind direction | outputs of the node Climate, mean values |
| Seasons, storms | in the weather model `terrane-climate` |
| Sea currents (drift, tide, along the coast, deep) | in `terrane-climate/src/ocean`; no node gives them out |
| Boat Routes | output of Road Network, `terrane-pack-route/src/network/boats.rs` |

## What to build

1. An output for the surface current: speed and direction, as the wind.
2. Inputs for wind and current on the node that makes the boat routes. Without them, the result
   stays as in 1.2.7, bit for bit.
3. The cost of a step becomes a travel time. It depends on the direction of the step:
   `time = length / (speed of the boat for this wind angle + current along the step)`.
   A boat cannot sail straight into the wind. A step that makes no way is closed.
4. The way there and the way back can differ. Each link gets both.
5. Seasons: a way can be good in summer and closed in winter. Storms and high waves cost more.
6. Harbours: calm places get more traffic. The travel time goes back to the trade of Settlements.
   This changes the history, so it needs its own setting or a new version of the node.

## Open questions

- Small worlds: the weather model is made for worlds of about 200 km and more. For a 16 km map, use
  one wind for the whole map and the tide along the coast.
- Boats of each level: rowing boat, simple sail, better sail. Find sources for their speed.
- How to show direction and season on the map without too many lines.

## Tests

No wind and no current: as 1.2.7. A strong current: the way there uses it, the way back avoids it.
Wind from one side: known best way on an open sea. Same bits for each thread count.
