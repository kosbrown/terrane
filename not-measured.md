# Not measured
All 844 effects are written. 840 were measured with a low and a high value or with each option. 4 were not, or show no visible change. 40 effects were measured a second time (random sample).
The points below come from the help, the docs or the code.

Not measured (4)
- render.camera_view, camera_from: "3D View" works only in the app. It was not tested there.
- route.route_grade, assist_curve: only the error for a wrong line number was tested. The example has one line.
- datamaps.occlusion, more_directions: on and off were run, but the change is too small to see.
- paint.paint_mask, bake_res: the mask after the button Flatten strokes was not measured.

Parts of an effect
- route.road_network, drawn_towns: that the width of a point is the size of the town is from the docs. Other widths did change the roads.
- paint.paint_mask, strokes: Erase was not tested.
- path.path, paths: editing by hand in the 3D view was not tested.
- compose.layer_stack, layers: Smooth min was not measured. Coverage 4 to 8 follow the docs.
- form3d.terrain_resynthesis: only the base case and Patch Size were run at the default settings. The other settings ran at simulation 256 with 256 candidates.
- erosion nodes, sim_res 0: the text is from the help and the code. No full build was compared.
- basic.output, usd_up_axis: only the text of the file was read. The scene was not opened in another program.
- surface.surface_style, button Expand: not used.
- Words about time ("takes more time", "faster") come from the help in many places. Not each one was timed.

Ports
- Input Masks of most nodes, input Water of Weather State, and output Flow direction of Hydraulic Erosion and Rill Lines: the text is from the docs or the code.
- Mask sets were followed through Hydraulic Erosion and the life nodes only.

Advice
- The lines "when", "not" and "similar" are advice from the docs and from what each node does. They are not measurements.

Tour
- No page has the line "You see it in: <output>" (plan 6.4). The final height and color were not tested for it.
- The try values of basic.output were built in a small test project, not in the tour. "layout: tiles" also needs Tile Size 64 in the same undo step.
- All runs used the CPU. The GPU was not tested.
- The program was 1.1.2. Changes of the code lane after it (for example a new node Combine Masks) are not in these pages.
