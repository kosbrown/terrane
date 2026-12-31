# Later: make only the outputs and keys that somebody reads

Status: a proposal, not in 1.2.7. It changes the plan and the cache keys of the engine.

**Problem.** A node must set each of its outputs, and `ctx.wants` is true for all of them. In the
row Mineral Deposits, Natural Ways, Resource Map, Settlements at 4096 pixels, Resource Map makes
21 maps of 64 MB and Mineral Deposits 14. Settlements reads none of them at that size: `prepare`
reads them at 1024 pixels, and the tile phase passes on only the four water keys.

**Idea.** After planning, one walk from the last step to the first collects what is read:

1. The target and the companions read their output. A step reads its inputs, its coarse inputs and
   its mask.
2. A new flag `NodeSpec::on_demand`, off by default. Only steps of nodes with it get the set.
3. A new method of the node, `mask_keys(input, wanted)`, says which keys of a mask set `eval` reads
   for the outputs that are wanted. The default is all keys. Resource Map gives the four water keys.
4. `ctx.wants(output)` and `ctx.wants_key(output, key)` answer from the set. An output that nobody
   reads may stay unset.
5. The set goes into the cache key of that step only. The steps after it keep their keys, because
   they read the same values.

**Gain.** Estimate, not measured: about 35 maps of 64 MB, so 2.2 GB of the row above.

**Price.** Another output of the same node is a new tile phase (`prepare` stays in the cache). A
tiled build and `evaluate_with_also` must put all outputs that they read into the set.

**What the contract forbids today.** A map with larger pixels than the request is no way out: the
engine refuses an output that does not cover the request exactly, and a tiled build joins the maps of
a mask set by their regions. A 16-bit sample type exists only for stored color tiles.
