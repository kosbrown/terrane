# Look of the places on the Settlements map (model for the Rust code)

`gen.py` makes the plan of one place, `draw.py` draws it, `onmap.py` puts places on a map of First Village.
All of it is our own work. Colors, shapes and rules here are the model; the numbers may change.

| Place | Picture |
|---|---|
| Hamlet | up to about 10 houses along 1 or 2 paths, a small open place |
| Village | houses in rows along 2 to 4 streets, gardens, a church |
| Town | blocks with narrow streets, a square, a church on green ground, a wall with towers and a gate at each road |
| City | as a town, larger, more gates, and a keep with its own wall |

Rules: no part stands in water, the wall follows the coast, each trade road ends at a gate or a street,
houses outside the gates stand along the roads. A place is drawn larger than its true size, so a person can read it on the map.
