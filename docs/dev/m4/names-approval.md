# M4 names: approval by the user

**Date:** 2026-12-23, about 19:40 UTC.

**Decision:** the user approved all new M4 names ("Approve all names"). This includes:

- the 11 rows with the status "proposed" in `docs/names.md` at that time (Tempestarium export, Viewport layers, Viewport layer actions, Viewport layers review fixes, Examples command, Output USD scene options, Linux package, Explainer and video commands, Import heightmap command, Import settings, Refine chips);
- the M4 rows that the running work still adds: guided tutorial, Generate heightmap, skirt removal and the M4 fix rounds.

**Procedure:** each "proposed" M4 row in `docs/names.md` gets the status "approved" before its merge to `main`. The strict names check (`cargo xtask names --strict`) must pass.

## Visual changes and golden images

**Date:** 2026-12-23, about 19:45 UTC.

**Decision:** the user approved the visual changes of the running M4 work and the new names again ("approve changes, namechanges"). This covers the golden images that change because of: the colour drape in Lit (viewport layers), the removal of the skirt walls under the mesh, the neutral grey base mesh, the guided tutorial and the Generate heightmap button. Each re-bless still needs before/after images in `docs/dev/m4/`.
