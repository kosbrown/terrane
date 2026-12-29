# Four map lessons

This file shows the texts of the data files in this folder. The data files are the source.

- `topographic-map.json`, `3d-picture.json`, `weather-map.json`, `life-and-civilization.json`: one lesson each.
- `catalog-map-types.json`: the role and the reason of each node, and the nodes that are not in the graph.
- `node-notes.json`: the note on each node card.

New parts of the lesson format, which the app does not have yet: `key` in targets and checks (it selects one node when a type is there two times), and the check `bypass_is`.

In the tables, Needed means that the map does not work without the node. Optional means that you can remove it.


## Make a topographic map

Draw contour lines, lakes, heights and a scale bar. About 10 minutes, 12 steps, 8 nodes. Template: Topographic Map.

**1. Open the map**  
Click Templates in the sidebar. Double-click Topographic Map. The first view is plain ground. The map comes in the next step.  
Look for: Templates, at the top of the sidebar.  
Check: Topographic Map is open.

**2. See the map**  
Double-click the Map Sheet node. The 3D view now shows a map. Brown lines join places of the same height. Lakes and streams are blue.  
Look for: The Map Sheet node, near the right end of the graph.  
Check: The 3D view shows Map Sheet (`sheet`).

**3. Look from above**  
Press 5 on the 3D view, or click Top at its top right. You now see the map as on paper. Turn the mouse wheel to move nearer.  
Look for: Top, at the top right of the 3D view.  
Check: The 3D view is turned.

**4. Draw fewer lines**  
The inspector shows the settings of Map Sheet. Set Contour Interval to 100 m. The step between two lines is now larger, so you see fewer lines. Lines that are close together show steep ground.  
Look for: Contour Interval, in the inspector on the right.  
Check: The setting `interval` of Map Sheet (`sheet`) is changed.

**5. Choose a style**  
Set Style to Hypsometric. Low ground is now green, and high ground is orange. You can select another style at any time.  
Look for: Style, in the inspector on the right.  
Check: The setting `style` of Map Sheet (`sheet`) is hypsometric.

**6. Follow the water**  
Double-click the Water Bodies node. Click Layers above the 3D view, and turn Water on. You see the lakes on plain ground. This node also finds the thin streams of the map.  
Look for: The Water Bodies node, in the middle of the graph.  
Check: The 3D view shows Water Bodies (`lakes`) and The water layer is on.

**7. Go back to the map**  
Double-click the Map Sheet node again. Its Water input gets the lakes and the streams. Without this wire, the map has no blue parts.  
Look for: The Map Sheet node, near the right end of the graph.  
Check: The 3D view shows Map Sheet (`sheet`).

**8. Try it without Blur**  
Click the Blur node and press Ctrl+E. The contour lines now have many small bends. Press Ctrl+E again to use Blur. Blur is optional: use it when you want calm lines.  
Look for: The Blur node, before Map Sheet in the graph.  
Check: `smooth` is bypassed, then `smooth` is in use.

**9. See which height it reads**  
Click the Blur node. Its wire starts at Water surface of Water Bodies, not at Height. Water surface is flat on a lake. With Height, contour lines cross the lakes.  
Look for: The Blur node, before Map Sheet in the graph.  
Check: You select Next.

**10. Nodes you do not need**  
Open Not in this graph on this card. Relief Shade and Value Lines are good nodes. But Map Sheet already draws the shading and the lines.  
Check: You select Next.

**11. Write a drawing**  
Click the Map Sheet node. Click Export SVG in the inspector, and choose a folder. You can change the lines of this file in a drawing program.  
Look for: Export SVG, under Actions in the inspector.  
Check: The action `graph.run_action` was done.

**12. Build the map**  
The 3D view shows a fast, coarse preview. Click Build in the toolbar, and wait until the build is complete. It writes the map as map.png and the height as height.png. Click Finish to end the lesson.  
Look for: Build, at the right end of the toolbar.  
Check: A build is complete.

### Nodes in this graph (8)

| Node | Frame | Role | Why | Other choice | Try without it | Tested |
|---|---|---|---|---|---|---|
| Noise `hills` | Ground | Needed | It is the ground of the full map. Without it, the land beside the mountains is empty. | Import: Import reads your own height picture. Then you do not need Noise. |  | Run |
| Landform `range` | Ground | Optional | It adds one clear mountain range. Without it, you get a map of low hills and large lakes. |  | Bypass | Run |
| Hydraulic Erosion `water` | Ground | Optional | Recommended. It cuts valleys, so the contour lines bend at the streams. Without it, many small lakes stay in the hollows. |  | Bypass | Run |
| Water Bodies `lakes` | Water | Optional | It finds the lakes and streams. Without it, the map has contour lines but no blue parts. |  | Change the wires | Run |
| Blur `smooth` | Map | Optional | It removes small bumps, so the contour lines are calm. Without it, the lines have many small bends. |  | Bypass | Run |
| Map Sheet `sheet` | Map | Needed | It draws the map: colors, shading, contour lines, numbers, scale bar and north arrow. |  |  | Run |
| Output `map_out` | Files | Needed | It writes the map picture when you build. |  |  | Run |
| Output `height_out` | Files | Optional | It writes the height as its own file. The map picture does not need it. |  |  | Run |

### Not in this graph

| Node | Why not | Kind | Tested |
|---|---|---|---|
| Relief Shade | Map Sheet does this. With the two together, the slopes are too dark. | Overlap | Run |
| Value Lines | Map Sheet does this, and it also writes the numbers. Use Value Lines on your own color map. | Overlap | Run |
| Palette Map | Map Sheet has its own colors. Dark colors from Palette Map make the contour lines hard to see. | Overlap | Run |
| Water Tint | Map Sheet draws its own water on top, so you see no change. | Overlap | Run |
| Thermal Erosion | It changes the ground by less than half a metre on average. The lines are 40 m apart. | Not needed | Run |
| Snow Cover | A map like this shows no snow. The snow only lifts the high ground a little. | Not needed | Run |
| Surface Style | It adds steps and cracks to the rock. Then the lakes and lines change, but the map does not become clearer. | Not needed | Run |
| Fine Detail | Its bumps are too small for this map. In the test, the picture did not change. | Not needed | Run |

### Notes on the node cards

- Noise `hills`: Rolling ground. It gives the map its valleys and low land.
- Landform `range`: One clear mountain range. A map with one main shape is easy to read.
- Hydraulic Erosion `water`: Rivers cut valleys. The contour lines then bend at the streams.
- Water Bodies `lakes`: Finds the lakes and the streams. Its Water output becomes the blue parts of the map.
- Blur `smooth`: Optional. Removes small bumps, so that the contour lines are calm. The height file does not change.
- Map Sheet `sheet`: Draws the map: colors, relief shade, contour lines, heights, grid, scale bar and north arrow.
- Output `map_out`: Writes the map picture when you build.
- Output `height_out`: Optional. Writes the height map.


## Make a 3D picture

Set the camera, the sun, the air and the water, and make a picture. About 15 minutes, 14 steps, 12 nodes. Template: 3D Picture.

**1. Open the picture**  
Click Templates in the sidebar. Double-click 3D Picture. Wait until the 3D view shows mountains with snow.  
Look for: Templates, at the top of the sidebar.  
Check: 3D Picture is open.

**2. Look at the terrain**  
Drag on the 3D view to turn the terrain. Look at the mountains, the snow and the low green ground. The water comes later: it needs its own layer.  
Look for: The 3D view, in the middle of the window.  
Check: The 3D view is turned.

**3. Find the camera**  
Click the Camera View node one time. The camera has its own angle. When you turn the 3D view, this angle does not change.  
Look for: The Camera View node, near the right end of the graph.  
Check: Camera View (`camera`) is selected.

**4. Make the first picture**  
Open the Terrain menu and click Render. If the window shows no folder, click Choose folder. Click Render in the Render window. This can take some minutes.  
Look for: Render, at the bottom of the Render window.  
Check: The action `graph.run_action` was done.

**5. Look at the picture**  
The render is complete. A message shows the name of the picture file. Open this file to see the picture.  
Check: You select Next.

**6. Put the sun low**  
Click the Camera View node. In the group Sun, set Elevation to 10 degrees. This changes only the picture, not the 3D view.  
Look for: Elevation, in the group Sun of the inspector.  
Check: The setting `elevation` of Camera View (`camera`) is 10.0.

**7. Add more haze**  
In the group Air, set Haze to 3. Far mountains become paler, so the terrain looks larger.  
Look for: Haze, in the group Air of the inspector.  
Check: The setting `haze` of Camera View (`camera`) is 3.0.

**8. Make the second picture**  
Open the Terrain menu and click Render. Click Choose folder and select another folder. The first picture then stays. Click Render in the Render window.  
Look for: Render, at the bottom of the Render window.  
Check: The action `graph.run_action` was done.

**9. Compare the two pictures**  
Open the two picture files. In the second picture, the light is warm and the shadows are long. The dark sides of the mountains are paler, because of the haze.  
Check: You select Next.

**10. See the water**  
Double-click the Water Bodies node. Click Layers above the 3D view, and turn Water on. Camera View gets the same water from Water depth. Without this wire, the picture shows green ground in the place of the lake.  
Look for: The Water Bodies node, in the frame Snow and water.  
Check: The 3D view shows Water Bodies (`lakes`) and The water layer is on.

**11. See the colors**  
Double-click the Color Layers node. It puts the snow color on the ground colors. Snow Cover tells it where the snow lies.  
Look for: The Color Layers node, in the frame Color.  
Check: The 3D view shows Color Layers (`layers`).

**12. Try it without the snow**  
Click the Snow Cover node and press Ctrl+E. The tops now show rock and green ground. Press Ctrl+E again to show the snow. Snow is optional: summer pictures do not need it.  
Look for: The Snow Cover node, in the frame Snow and water.  
Check: `snow` is bypassed, then `snow` is in use.

**13. Do not light it twice**  
Open Not in this graph on this card. Camera View adds the sun and the shadows. Light Bake before the camera adds them a second time, and the picture is too dark.  
Check: You select Next.

**14. Make your own picture**  
Click the Camera View node. Change View From to put the camera at another side. Then open the Terrain menu, click Render, and click Render in the window. Click Finish to end the lesson.  
Check: You select Next.

### Nodes in this graph (12)

| Node | Frame | Role | Why | Other choice | Try without it | Tested |
|---|---|---|---|---|---|---|
| Noise `hills` | Ground | Needed | It makes the low ground and the hollows for the lake, in front of the mountains. | Import: Import reads your own height picture. Then turn the camera to its best side. |  | Code only |
| Landform `range` | Ground | Needed | It makes the mountains. Without it, the picture shows only water and low hills. |  |  | Run |
| Hydraulic Erosion `water` | Ground | Optional | It cuts valleys, and light and shadow show them. Without it, the mountain sides have less form. |  | Bypass | Run |
| Fine Detail `crags` | Ground | Optional | It adds small rocks and ledges. Without it, the mountain sides look smooth. |  | Bypass | Run |
| Snow Cover `snow` | Snow and water | Optional | It puts snow on the high ground. Without it, you get a summer picture. | A lower Snow Line of Palette Map also makes white tops, but with less snow and only as a color. | Bypass | Run |
| Water Bodies `lakes` | Snow and water | Optional | It makes the lake. Without it, the picture shows green ground in the place of the water. |  | Change the wires | Run |
| Palette Map `ground` | Color | Needed | It gives the ground its natural colors: green, soil and rock. |  |  | Code only |
| Palette Map `snow_color` | Color | Optional | You need it only with Snow Cover. It gives one white color for the snow. |  | Disconnect its output | Run |
| Color Layers `layers` | Color | Optional | You need it only with Snow Cover. It puts the snow color where the snow lies. |  | Bypass | Run |
| Camera View `camera` | Camera | Needed | It is the camera, the sun and the air. Its button Render writes the picture. |  |  | Code only |
| Output `color_out` | Files | Optional | It writes the colors as a flat file. The picture of the camera does not need it. |  |  | Run |
| Output `height_out` | Files | Optional | It writes the height as its own file. The picture of the camera does not need it. |  |  | Run |

### Not in this graph

| Node | Why not | Kind | Tested |
|---|---|---|---|
| Light Bake | Camera View has its own sun. With the two together, the light is there twice and the picture is too dark. | Makes it worse | Run |
| Sun Shadow | Camera View makes the shadows. With a second set, the dark sides become almost black. | Makes it worse | Run |
| Relief Shade | Camera View already shades the slopes. A second shading makes the mountains darker. | Overlap | Run |
| Occlusion | Camera View already makes deep valleys darker. Occlusion does this a second time. | Overlap | Run |
| Water Tint | Camera View colors the water itself. With Water Tint, you see almost no change. | Overlap | Run |
| Map Sheet | Its lines and numbers are part of the picture, so they lie on the mountains. | Makes it worse | Run |
| Thermal Erosion | It makes slopes of loose rock. You see only a small change from this distance. | Not needed | Run |

### Notes on the node cards

- Noise `hills`: Low ground with hollows. It gives the lake its bays and flat shores.
- Landform `range`: The mountains. Placement moves them to the back of the picture, behind the lake.
- Hydraulic Erosion `water`: Optional. Cuts valleys. Light and shadow show them clearly.
- Fine Detail `crags`: Optional. Adds small crags to steep rock, so the mountains do not look smooth.
- Snow Cover `snow`: Optional. Puts snow on the high ground. Its Snow output says where the snow lies.
- Water Bodies `lakes`: Fills the low ground with water. Camera View needs its Water depth.
- Palette Map `ground`: Natural colors. Snow Line is 1, because the snow has its own layer.
- Palette Map `snow_color`: One color for the snow.
- Color Layers `layers`: Puts the snow color where the snow lies.
- Camera View `camera`: The camera, the sun and the air. A low camera shows the mountains in the lake. Run Render to write the picture.
- Output `color_out`: Optional. Writes the color map. The picture of the camera does not need it.
- Output `height_out`: Optional. Writes the height map.


## Make a weather map

Show the rain of one year and the clouds of one moment. About 10 minutes, 14 steps, 15 nodes. Template: Weather Map.

**1. Open the map**  
Click Templates in the sidebar. Double-click Weather Map. The first view shows clouds over land and sea.  
Look for: Templates, at the top of the sidebar.  
Check: Weather Map is open.

**2. A large world**  
Click an empty place in the graph. The inspector shows a Width of 409600 m, which is about 410 km. Weather needs a world of 200 km or more. In a small world, the weather does not fit the real size.  
Look for: An empty place in the graph, below the 3D view.  
Check: You select Next.

**3. See the rain**  
In the frame Rain map, double-click the Map Sheet node. The colors show the rain of one year. On land, brown is little rain and green is more. Blue is the most, and it lies on the mountains.  
Look for: The Map Sheet node, in the frame Rain map.  
Check: The 3D view shows Map Sheet (`sheet`).

**4. Look from above**  
Press 5 on the 3D view, or click Top at its top right. You now see the map as on paper. Turn the mouse wheel to move nearer.  
Look for: Top, at the top right of the 3D view.  
Check: The 3D view is turned.

**5. Find the source**  
Click the Climate node one time. It makes one year of weather from the ground, the sea and the wind. A double-click shows only plain ground, because its first output is the height.  
Look for: The Climate node, in the frame Rain map.  
Check: Climate (`climate`) is selected.

**6. Show the temperature**  
Set Map to Temperature. High ground is a little lighter, because it is colder. Then set Map to Rainfall again.  
Look for: Map, in the inspector on the right.  
Check: The setting `map` of Climate (`climate`) is temperature, then The setting `map` of Climate (`climate`) is rainfall.

**7. Turn the wind**  
Set Wind from to 90 degrees. The wind now comes from the east, and the east side of the mountains gets more rain. The change is small: look at the edges of the blue area. Then set Wind from to 270 degrees again.  
Look for: Wind from, in the inspector on the right.  
Check: The setting `wind_from` of Climate (`climate`) is 90.0, then The setting `wind_from` of Climate (`climate`) is 270.0.

**8. See the clouds**  
In the frame Clouds, double-click the Color Layers node. White clouds lie on the land and the sea. Thin clouds let the ground show through.  
Look for: The Color Layers node, in the frame Clouds.  
Check: The 3D view shows Color Layers (`clouds`).

**9. Change the clouds**  
Click the Weather State node. Change Seed in the inspector. The day and the ground stay the same, but the clouds are different.  
Look for: The Weather State node, in the frame Clouds.  
Check: The setting `seed` of Weather State (`moment`) is changed.

**10. Make hard clouds**  
In the frame Clouds, click the Blur node and press Ctrl+E. The clouds now have hard edges at the coast and on the mountains. Press Ctrl+E again to make them soft.  
Look for: The Blur node, in the frame Clouds.  
Check: `cover` is bypassed, then `cover` is in use.

**11. Climate or Weather State**  
Climate gives the sum of a year or a season. Weather State gives one moment. Use Climate for rain and snow, and Weather State for clouds.  
Check: You select Next.

**12. What the colors mean**  
Terrane has no legend for these colors yet. On land, brown means little rain, green means more, and blue means the most. Write this next to your map.  
Check: You select Next.

**13. Nodes you do not need**  
Open Not in this graph on this card. Here, Water Bodies puts many small lakes on the land. Map Sheet already draws the sea.  
Check: You select Next.

**14. Build the map**  
The 3D view shows a fast, coarse preview. Click Build in the toolbar, and wait until the build is complete. It writes the rain as climate-map.png and the clouds as clouds.png. Click Finish to end the lesson.  
Look for: Build, at the right end of the toolbar.  
Check: A build is complete.

### Nodes in this graph (15)

| Node | Frame | Role | Why | Other choice | Try without it | Tested |
|---|---|---|---|---|---|---|
| Noise `ground` | Land | Needed | It makes the low land, the islands and the sea. The weather needs land and water. | Import: Import reads your own height picture. Use a world of 200 km or more, and set Low below the sea level. |  | Code only |
| Landform `range` | Land | Optional | It puts a long mountain range in the way of the wind. Without it, the land has little rain. |  | Bypass | Run |
| Climate `climate` | Rain map | Needed | Needed for the rain map. It gives the rain of a year. Weather State cannot do this. |  |  | Code only |
| Map Sheet `sheet` | Rain map | Optional | It draws the sea, the coast, the contour lines and the scale bar. Without it, you see only colors. |  | Bypass | Run |
| Weather State `moment` | Clouds | Needed | Needed for the clouds of one moment. Climate gives only the mean clouds of a season or a year. |  |  | Run |
| Palette Map `land` | Clouds | Needed | It colors the land and the sea below the clouds. |  |  | Code only |
| Map Sheet `shaded` | Clouds | Optional | It adds only the shading of the mountains. Without it, the land looks flat. | Relief Shade: Relief Shade gives almost the same picture. Set its Exaggeration to 12. | Bypass | Run |
| Convert `heights` | Clouds | Needed | Blur and Field Math need numbers, but the cloud cover is a mask. Without it, the wire does not fit. |  |  | Run |
| Blur `cover` | Clouds | Optional | It makes the clouds soft. Without it, they have hard edges at the coast and on the mountains. |  | Bypass | Run |
| Noise `puffs` | Clouds | Needed | It makes the small shapes of the clouds. Without it, you see only large soft spots. |  |  | Run |
| Field Math `shapes` | Clouds | Needed | It adds the cloud cover and the small shapes. |  |  | Code only |
| Palette Map `white` | Clouds | Needed | It makes white where there are clouds, and transparent where the sky is clear. |  |  | Code only |
| Color Layers `clouds` | Clouds | Needed | It puts the clouds on the land and the sea. |  |  | Code only |
| Output `climate_out` | Files | Needed | It writes the rain map. Delete it when you want only the clouds. |  |  | Run |
| Output `clouds_out` | Files | Needed | It writes the cloud picture. Delete it when you want only the rain map. |  |  | Run |

### Not in this graph

| Node | Why not | Kind | Tested |
|---|---|---|---|
| Water Bodies | It makes many small lakes in this large world. Map Sheet already draws the sea. | Makes it worse | Run |
| Water Tint | The sea has its color from Palette Map or Map Sheet. Water Tint only makes it darker. | Overlap | Run |
| Hydraulic Erosion | The rain map stays almost the same. The weather reads only the large shape of the ground. | Not needed | Run |
| Snow Cover | It puts snow on the ground, but you do not see it on this map. Climate can show the snowfall. | Not needed | Run |

### Notes on the node cards

- Noise `ground`: Low land, islands and sea. The world is 410 km wide: weather needs a large world.
- Landform `range`: A long mountain range across the west wind. The air rises over it, so more rain falls there.
- Climate `climate`: One year of weather. Map selects what the colors show.
- Map Sheet `sheet`: Puts the climate colors under contour lines, a scale bar and a north arrow.
- Weather State `moment`: The weather of one moment. It says where the clouds are. Change Seed or Day for other clouds.
- Palette Map `land`: Blue sea and green land below the clouds. One ramp colors both, because the sea level is at 0 m.
- Map Sheet `shaded`: Adds relief shade and keeps your colors. This map has no lines, because the clouds go on top of it.
- Convert `heights`: Turns the cloud cover from a mask into numbers from 0 to 1. Blur and Field Math need such numbers.
- Blur `cover`: Optional. Makes the cloud cover soft. Without it, clouds have hard edges at the coast and on the mountains.
- Noise `puffs`: The small shapes of the clouds. The weather grid is too coarse for them.
- Field Math `shapes`: Adds the cloud cover and the small shapes. A cloud stands where the sum is high.
- Palette Map `white`: White clouds with gray thin parts. The left end of the ramp is transparent, so you see the land between the clouds.
- Color Layers `clouds`: Puts the clouds over the land and the sea.
- Output `climate_out`: Writes the climate map.
- Output `clouds_out`: Writes the cloud picture.


## Make a life and civilization map

Show forests, towns, fields, roads and a border on one map. About 12 minutes, 15 steps, 24 nodes. Template: Life and Civilization.

**1. Open the map**  
Click Templates in the sidebar. Double-click Life and Civilization. The first view shows the finished map.  
Look for: Templates, at the top of the sidebar.  
Check: Life and Civilization is open.

**2. Look from above**  
Press 5 on the 3D view, or click Top at its top right. You now see the map as on paper. Turn the mouse wheel to move nearer.  
Look for: Top, at the top right of the 3D view.  
Check: The 3D view is turned.

**3. Start with the land**  
In the frame Land, double-click the Hydraulic Erosion node. You see only the ground. Mountains stand in the north, and low ground lies in the south. People need flat ground near water.  
Look for: The Hydraulic Erosion node, in the frame Land.  
Check: The 3D view shows Hydraulic Erosion (`water`).

**4. Go back to the map**  
In the frame Map, double-click the Map Sheet node. Keep this view for the next steps.  
Look for: The Map Sheet node, in the frame Map.  
Check: The 3D view shows Map Sheet (`sheet`).

**5. See the life**  
In the frame Life, click the Plant Cover node one time. It decides where forest, bushes and grass grow. A double-click shows only a mask: white where plants grow.  
Look for: The Plant Cover node, in the frame Life.  
Check: Plant Cover (`plants`) is selected.

**6. Change the plants**  
Set Biome to Boreal. The land becomes dark green, as in a cold country. You can select other plants at any time.  
Look for: Biome, in the inspector on the right.  
Check: The setting `biome` of Plant Cover (`plants`) is boreal.

**7. Where are the towns**  
In the frame Towns and roads, click the Fragment Scatter node. Terrane has no town node yet, so this rock node is a stand-in. The map uses only its points: each point is a town. Band Select keeps the towns on low ground.  
Look for: The Fragment Scatter node, in the frame Towns and roads.  
Check: Fragment Scatter (`towns`) is selected.

**8. Move the towns**  
Set Seed to 6. The towns are at other places, and the roads follow them. With some other seeds, a long road goes over the mountains.  
Look for: Seed, in the inspector on the right.  
Check: The setting `seed` of Fragment Scatter (`towns`) is changed.

**9. Follow the roads**  
Click the Road Network node. It joins the towns with roads and goes around steep ground. A road can cross the sea. The map draws the water on top, so you do not see that part.  
Look for: The Road Network node, in the frame Towns and roads.  
Check: Road Network (`roads`) is selected.

**10. Build more roads**  
Set Road reuse to 1. A new road does not have to join an old road now. You see more roads between the towns.  
Look for: Road reuse, in the inspector on the right.  
Check: The setting `reuse` of Road Network (`roads`) is 1.0.

**11. Fields and houses**  
In the frame Towns and roads, click the Point Stamp node. It gives each town a circle: houses in the middle and fields around them. The circles are a simple stand-in for fields and houses.  
Look for: The Point Stamp node, in the frame Towns and roads.  
Check: Point Stamp (`around`) is selected.

**12. Move the border**  
In the frame Border, click the Path node. Press P, and drag one of the points in the 3D view. The border and the country change with the line.  
Look for: The Path node, in the frame Border.  
Check: The setting `paths` of Path (`border`) is changed.

**13. Hide one layer**  
Click Done to end the drawing, then click the Color Layers node in the frame Map. Click the eye next to Layer 2 to hide the fields and houses. Click the eye again to show them. Layer 1 is the plants, Layer 3 the country, Layer 4 the border and Layer 5 the roads.  
Look for: The Color Layers node, in the frame Map.  
Check: The setting `layers` of Color Layers (`layers`) is changed, then The setting `layers` of Color Layers (`layers`) is changed.

**14. Nodes you do not need**  
Open Not in this graph on this card. Rock Scatter also gives points, but it gives thousands of them. For places that you choose, use Drawn towns of Road Network.  
Check: You select Next.

**15. Build the map**  
The 3D view shows a fast, coarse preview. Click Build in the toolbar, and wait until the build is complete. It writes the map as map.png and the ground as height.png. Click Finish to end the lesson.  
Look for: Build, at the right end of the toolbar.  
Check: A build is complete.

### Nodes in this graph (24)

| Node | Frame | Role | Why | Other choice | Try without it | Tested |
|---|---|---|---|---|---|---|
| Noise `hills` | Land | Needed | It makes the low hills, the bays and the sea. |  |  | Code only |
| Landform `mountains` | Land | Optional | It puts mountains in the north. Without it, towns and fields also lie there. |  | Bypass | Run |
| Hydraulic Erosion `water` | Land | Optional | It cuts valleys and fills hollows. Without it, small lakes stay between the towns. |  | Bypass | Run |
| Water Bodies `lakes` | Land | Needed | It finds the sea, the lakes and the streams. The plants, the towns and the map use its outputs. |  |  | Code only |
| Band Select `lowland` | Towns and roads | Optional | It keeps towns in the heights from 15 m to 90 m. Without it, towns and roads also go into the mountains. |  | Disconnect its output | Run |
| Fragment Scatter `towns` | Towns and roads | Needed | A stand-in, because Terrane has no town node yet. Each of its points is a town. | Drawn towns puts towns at places that you choose. They get roads, but no fields and no houses. |  | Code only |
| Road Network `roads` | Towns and roads | Needed | It joins the towns with roads and goes around steep ground. |  |  | Run |
| Route Grade `grade` | Towns and roads | Optional | It cuts the roads into the ground of the height file. The map picture stays the same without it. |  | Bypass | Run |
| Point Stamp `around` | Towns and roads | Needed | Needed for the fields. It makes a cone at each town: high at the town and low around it. |  |  | Run |
| Band Select `flat` | Fields | Optional | It keeps fields and houses on flat ground. Without it, some fields also lie on slopes. |  | Disconnect its output | Run |
| Plant Cover `plants` | Life | Needed | It is the life of the map: forest, bushes and grass. | Habitat Layers: Habitat Layers uses your own plants. It gives masks but no color, so you must color them yourself. |  | Run |
| Palette Map `ground` | Life | Needed | It colors the ground where no plants grow. |  |  | Code only |
| Palette Map `land_use` | Fields | Needed | It makes the fields yellow and the houses red. Far from a town it is transparent. |  |  | Run |
| Distance Field `road_line` | Towns and roads | Needed | It makes the thin lines of the roads wide enough to see. | Surface of Route Grade shows the real road. It is narrower, so it is harder to see. |  | Code only |
| Palette Map `road_color` | Towns and roads | Needed | It gives one color for the roads. Terrane has no node for a single color. |  |  | Code only |
| Path `border` | Border | Needed | Needed for a border. You draw the line yourself. |  |  | Code only |
| Path Roughen `rough` | Border | Optional | It gives the drawn line small bends. Without it, the border is straight between its points. |  | Bypass | Run |
| Region Mask `country` | Border | Optional | It selects the area inside the border. Without it, the country has no color of its own. |  | Hide the layer 3 | Run |
| Distance Field `border_line` | Border | Optional | It makes the border line. Without it, only the color of the country shows where the border is. |  | Hide the layer 4 | Run |
| Palette Map `country_color` | Border | Needed | It gives one color for the country and the border line. |  |  | Code only |
| Color Layers `layers` | Map | Needed | It puts plants, fields, country, border and roads on the ground, one after the other. |  |  | Code only |
| Map Sheet `sheet` | Map | Optional | It draws the water, the shading, the scale bar and the north arrow. Without it, the sea is brown. |  | Bypass | Run |
| Output `map_out` | Map | Needed | It writes the map picture when you build. |  |  | Run |
| Output `height_out` | Map | Optional | It writes the ground with the roads in it. The map picture does not need it. |  |  | Run |

### Not in this graph

| Node | Why not | Kind | Tested |
|---|---|---|---|
| Rock Scatter | It also gives points, but thousands of them. Road Network then makes too many roads on the mountains. | Makes it worse | Run |
| Habitat Layers | Its points are plants on all of the land. As towns, they make roads everywhere. | Makes it worse | Run |
| Flatten Area | It makes flat ground for one town. You must draw a line around each town for it. | Not needed | Code only |
| Mask Collector | Color Layers takes each mask on its own wire. | Not needed | Code only |
| Mask Split | The nodes here give each mask on its own output. | Not needed | Code only |
| Water Tint | Map Sheet already draws the water of this map. | Overlap | Code only |

### Notes on the node cards

- Noise `hills`: Low hills and bays. People need flat ground near water.
- Landform `mountains`: A range in the north. Roads must find a way around it.
- Hydraulic Erosion `water`: Makes valleys and fills hollows, so that fewer small lakes stay on the low ground.
- Water Bodies `lakes`: Finds the sea, the lakes and the streams.
- Band Select `lowland`: Says where a town is possible: above the sea and below the high ground.
- Fragment Scatter `towns`: A stand-in for a town node. The map uses only its Points: each point is a town. Its rocks are not used.
- Road Network `roads`: Links the towns with roads. The roads go around steep ground.
- Route Grade `grade`: Optional. Cuts the roads into the ground. Only the height file changes, not the map.
- Point Stamp `around`: Makes one cone at each town. A high value is near a town. It does not change the terrain.
- Band Select `flat`: Fields and houses are only on flat ground.
- Plant Cover `plants`: Forest, bushes and grass. This is the life of the map.
- Palette Map `ground`: The ground below the plants.
- Palette Map `land_use`: Fields around the towns, houses in the middle. The left end of the ramp is transparent.
- Distance Field `road_line`: Makes the roads wide enough to see on a map.
- Palette Map `road_color`: One color for the roads.
- Path `border`: The country border. Draw it with the Path tool.
- Path Roughen `rough`: Optional. Gives the drawn border small natural bends.
- Region Mask `country`: The area inside the border.
- Distance Field `border_line`: The border as a line.
- Palette Map `country_color`: One color for the country.
- Color Layers `layers`: Puts the parts of the map on the ground: plants, land use, country, border, roads.
- Map Sheet `sheet`: Adds relief shade, water, a scale bar and a north arrow.
- Output `map_out`: Writes the map picture.
- Output `height_out`: Optional. Writes the height with the roads cut in.
