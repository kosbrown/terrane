# Later: the 3D view shows new heights and new colors together

Status: a proposal, not in 1.2.7. It changes the 3D view of the app.

**Problem.** After a change, for example of Years in Settlements, the 3D view is gray for a short
time (less than 1 s without a graphics card). The status bar already says "Ready". Version 1.1.7
has the same code.

**Reason.** `RenderBridge::apply_prepared` (`crates/terrane-app/src/render_bridge.rs`) shows the new
heights and removes the color pages. Only then `want_colors` starts a second job for the new color
pages. The preview steps 256, 512 and 1024 have different pages, so the old colors cannot stay.

**Idea.**

1. The job that prepares the heights also makes the color pages, when the scene has a color. The
   heights and the colors then go to the graphics card together.
2. `want_colors` stays for a change of the display mode or of the Color layer.
3. The status bar says "Ready" only when the 3D view has no job left.

**Cost.** Each preview step comes a little later, by the time of its color pages. Measure this at
1024 and at 4096 pixels first. If it is too long at 4096, use the idea only up to 1024.

**Test.** View a color, change a parameter two times and go back to the first value (the results
come from the cache). No picture between the two values may be without color.
