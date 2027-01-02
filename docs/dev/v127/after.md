# After 1.2.7: memory and time of very large builds

This was the plan after 1.2.7. Version 1.1.7 has the same fault. The section "Done after 1.2.8" tells
what is built and what is still open.

## What happens

The template 3D Picture, built at 16,384 px on the CPU with a memory budget of 5 GB, takes much
more memory than its budget. The time estimate is much too low.

| | Plan | Measured |
| --- | --- | --- |
| Peak memory, 1.2.7 | 5.0 GiB | 11.2 GB |
| Peak memory, 1.1.7 | not read | 11.9 GB or more: the system stopped it |
| Time | 1,458 s for 64 tiles | 1,220 s for the first 4 tiles |
| Time | 1,458 s for 64 tiles | still 4 tiles after 45 minutes, then stopped |

The measured GB are process sizes in millions of KiB. The machine has 4 cores and 16 GB.

## Why: memory

1. In a build finer than its simulation, a node with a simulation reads its inputs at twice the
   simulation size (`supersample` in `eval/engine.rs`).
2. Snow Cover has a simulation of 4,506 px, so it reads Fine Detail at 9,012 px.
3. Fine Detail reads Hydraulic Erosion at 9,014 px, in one piece. The tiles are 2,048 px.
4. The scheduler reserves 2,479 MiB for the outputs and 9,325 MiB for the work of this one job.
   That is 11.5 GiB with a budget of 5 GiB.
5. The job starts all the same, because one job always runs (`force_reserve` in `eval/sched.rs`).

So the scheduler knows the size, but the budget cannot stop the job. The plan does not know it:
`peak_worker_bytes` in `build/plan.rs` looks at one tile of each node (934 MiB here), and
`add_world_fields` counts only the outputs of a large step, not its work. `peak_bytes` then cuts
the kept results at the budget.

This is not only Snow Cover. It can come with each node with a simulation that reads another one
in a build finer than both.

At 8,192 px with a context of 2,048 px the same job has 5,530 px: 4.5 GiB reserved. The memory of
the process went from 1.5 to 4.3 GiB in it. So the work of 14 layers with 2 channels in
the cost of the node is higher than the real use. The real use is about 22 layers of 4 bytes for
each pixel of the padded area.

## Why: time

Not measured yet; these are the likely causes.

- The plan lists the simulation of Hydraulic Erosion two times at 4,506 px: with the inputs at
  twice the size, and without. The estimate can count only one.
- The large jobs of 9,014 and 5,530 px are perhaps not in the estimate.
- In the build at 8,192 px the job of 5,530 px ran again in each of the three blocks that were
  seen. With a small budget the engine throws the result away and makes it again.

## Repairs, in this order

1. **Tell the truth in the plan.** Count the largest single job (`job_bytes`: outputs and work) in
   the peak, in the estimate and in the check before the build. Small, and no result changes.
2. **Make large inputs of a simulation in tiles.** When such a step does not fit in the budget,
   make it in tiles of at most 4,096 px and put them together. The peak of this build should then
   be near 5 GB; this is a guess until it is measured. A node result must have the same bits in
   tiles and in one piece. Test this for each node before the change goes in.
3. **Keep the large result on disk.** Put it in the tile store of the build, so that each block
   reads it and no block makes it again. This should save most of the lost time.
4. **Measure the time** of each step of one block, then repair the estimate.
5. Measure the layers of Hydraulic Erosion again and correct its cost.

## Rules and checks

- No terrain result may change: the hashes of all templates, direct and tiled, stay equal.
- Build 3D Picture at 16,384 px with a budget of 5 GB. The peak must stay below 6 GB.
- The plan must be within 25 % of the measured peak and within a factor of 2 of the time.
- A build at 4,096 px must not be slower.

Until then: a build at 16,384 px with Hydraulic Erosion and Snow Cover needs a machine with more
than 16 GB, or no other large program at the same time.

## Done after 1.2.8

### Why the budget did not hold

The memory gate of a request (`MemoryGate` in `eval/exec.rs`) counted only its own jobs. It did not
count the pinned results, the results that come from another request, the kept tiles and the states of
the simulations. The cost of the nodes also counted 3 maps for a set of masks; real sets have 11 to
31. So a build with a budget of 7 GB could take 10 to 13 GB. The simulations also read fields of two
times their size in one piece, and each block made them again.

### What is new

1. **The context pass** (`eval/context.rs`). Before the first tile, the build makes all that its
   simulations read, in tiles of about 2,048 px, and then runs the simulations. The results that the
   tiles read stay in memory (`ContextPins`). Each large input is made one time for all blocks. A
   kept field has only the outputs that are read, so it has a key of its own (`part_key`). A plan
   takes it only when it has all that the plan needs (`ContextPins::serves`).
2. **Smaller pixels in tiles.** A field that a simulation reads with larger pixels is made smaller
   tile by tile (`reduction`). It is never there in one piece.
3. **Paths and points** do not depend on the region. When only these are read, the pass makes one
   tile of at most 512 px.
4. **Kept tiles on the disk** (`eval/bank.rs`, `eval/spill.rs`). When the part for kept results is
   full, the oldest go to `kept` in the scratch folder, without loss. A checksum finds a damaged part.
5. **An honest gate.** What is held for the whole run goes off the limit (`MemoryGate::less`).
6. **Costs that are measured:** `mask_maps`, `prepare_layers` and `state_layers` in `NodeSpec`.
7. **The check before a build** adds 10 % to the calculated least memory.
8. **Each tile is in the journal when it is ready,** not only after its block.
9. **One request for all layers of one node.** The layers of a splat map, or the height and the mask of
   a mesh, come from the same tiles (`TiledOpts::more_ports`).
10. **The points of the export** also read the results of the pass.
11. **The disk part of the plan** asks for half of the bytes of the waiting tiles, because these go with
   their last reader and are packed.

A build with one tile of at most 2,048 px, and a build in one piece, work as before. So does a node that
reads a field of the whole world at more than 8,192 px.

### Measured

Linux, 4 cores, 16 GB, CPU only, 4 threads, a project with 21 nodes and many simulations. Memory is the
highest size of the process.

| Image / context / tile | Budget | 1.2.8 | Now |
| --- | --- | --- | --- |
| 8,192 / 4,096 / 2,048 | 8 GB | not run here | 7,496 MiB, 1,113 s |
| 8,192 / 4,096 / 2,048 | 5 GB | not run here | 5,593 MiB, 972 s |
| 8,192 / 2,048 / 2,048 | 4 GB | not run here | 3,700 MiB, 820 s |
| 8,192 / 1,024 / 2,048 | 7 GB | not run here | 6,499 MiB, 511 s |
| 4,096 / 1,024 / 2,048 | default | stopped at 12,719 MiB after 654 s | 5,989 MiB, 150 s |
| 4,096 / 512 / 1,024 | default | 10,551 MiB, 1,165 s | 5,812 MiB, 148 s |
| 2,048 / 512 / 512 | default | 6,347 MiB, 104 s | 4,227 MiB, 70 s |

With one thread the build of 8,192 / 1,024 takes 6,108 MiB, so the memory does not grow with each thread.
More than 4 cores are not measured.

Where both versions finish, the files have the same hashes. This is also so for all templates at
2,048 / 512 / 512, and for seven of them at 1,024 / 256 / 256. 1.2.8 cannot finish the builds at 8,192 px on this computer, so their hashes are
not compared.

### Open

- A resume runs the simulations again. Their states cannot go to the disk yet.
- 3D Picture at 16,384 px is not measured again.
- The time of the plan is still a rough value.
