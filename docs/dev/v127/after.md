# After 1.2.7: memory and time of very large builds

This is a plan for the next update. Nothing here is in 1.2.7. Version 1.1.7 has the same fault.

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
