# Changelog

All notable changes to Terrane are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The version numbers follow the rule in
[docs/dev/versions.md](docs/dev/versions.md).

## 1.2.9 - 2027-01-02

Large builds fit on small computers, each build writes a report, lava stops at the water, and settlements are
easy to place.

### Added

- **Towns are easier to put on the map.** Click the ground with the right mouse button and choose Add settlement
  here. A selected place has a ring with two handles: one changes its number of people, one turns its streets
  and houses. New look draws the place in another way. Edit settlements is now also above the list My places.
- **See where you point.** The caption at the bottom right of the 3D view shows X, Y and the height of the
  ground under the pointer.
- **The squares of the nodes also show during a build**, in the same place and with the same colors as for a
  preview. Each square fills from the bottom to the top while its node calculates: with the part that the node
  tells, and with its finished tiles. This is also in the preview.
- **Force resume in the Build tab.** It continues a stopped build also when the free memory or disk looks too
  small. The build still stops before the computer runs out of memory.
- **Each build has a report**, also with debug mode off. It says the result, the time, the highest memory and, when
  the build stopped, the likely cause and what to do. Then come the settings, the steps, the time of each node,
  the memory over time and the events. The report is there also when the system stops the build, or when Terrane
  or the computer stops. The newest 20 stay in `~/.local/state/terrane/builds`. Terrane sends nothing.
- **Build report in the Build tab**: time, memory, a graph of the memory, the steps and the slowest nodes, with
  Copy report, Save report... and Open report folder. Earlier builds lists the builds before, to compare them.
- **The log of debug mode tells more about a build:** its settings, each step, the time of each node, and the
  memory of the build, of the app and of the computer.
- **Steam where lava meets water.** Lava Flow has the new output Steam and Lava Tint the new input Steam.
  A thin white line of steam then lies where hot lava runs into the sea or a lake. The template Volcano Island has it.
  In an old project, connect the two or use Auto connect.

### Changed

- **Lava stops at the sea and at lakes.** It ran on under the sea and glowed there, and in a lake it lay in
  a dry pit below the water. Now it turns to dark rock at the shore and makes a little new land with an uneven
  edge. A small lake can fill up with rock. A crater full of lava stays as it is. This also changes old projects
  in which lava runs into the sea or a lake; there the lava on land changes a little, too. For the old look, turn
  off the new setting Stop at water of Lava Flow. When it is on, lava also stops in dry hollows that can hold a
  lake, also in a project without Water Bodies.
- **Large builds need much less memory and time.** A build that is finer than its simulations first makes what
  the simulations read, in parts and one time only. Large results that wait go to the disk. A test project with
  many nodes at 8,192 px and a context resolution of 2,048 px now needs 3.6 GiB with a memory budget of 4 GB.
  The same project at 4,096 px with a context resolution of 512 px is ready in about 2.5 minutes, before in 19
  minutes. All results stay the same.
- **A stopped build keeps each finished tile.** Before, it kept only finished blocks of tiles. The simulations
  still run again after Resume.
- **A mask and a set of masks are easy to tell apart.** One mask has a green circle and one line. A set of masks has
  its own color, a stack of sheets and a double line, and the list of port types below the graph shows it too.
  "Mask" is now always one, and "Mask set" is always many: the port Masks is now **Mask set**, Mask Collector
  is **Mask Set Merge**, Mask Split is **Mask Set Split**, and Combine Masks is **Mask Combine**. Old projects
  open as before.
- During a build, the debug window shows only the GPU memory in use. The small limit of the window at that time
  looked like the size of the graphics card.

### Fixed

- **A build stays near its memory budget.** It did not count the results that it keeps, the states of the
  simulations and a part of the masks, so it could take much more memory and then stop.
- **The plan of a build tells the needed memory better.**
- **The app keeps much less memory while it waits.** After a preview it kept every result of the graph, up to half of
  the computer's memory. Now it keeps what takes long to calculate again, 1 to 3 GB.
- **A build with the GPU starts at once.** It tested every GPU node again, with all nodes before it, and showed
  "Building (start)" for minutes. It now uses the test results that the app stored.
- **A new build right after a cancelled build could fail** with "Directory not empty". It now waits until the old files
  are gone.
- **The names of the inputs and outputs of a node can always be read.** Long names ran into each other. Now an
  input and an output share a row only when both names fit.
- A long message in the bar at the bottom no longer runs into the names of the keys.
- **The column Kind in the list My places is wide enough.** "By itself" was cut in a narrow Inspector.
- **Resume was missing after a build stopped.** The app showed "Build failed" and no Resume button. The button is
  now there after each stop, and also when the system ended the build. The finished tiles are kept.

## 1.2.8 - 2027-01-01

Terrane uses less memory and works faster, a build does not start when it cannot fit, and Auto connect repairs
your wires and tells you why.

### Added

- **Auto connect** (`Ctrl+Shift+L`, the Graph menu and the menu of a card) connects open inputs and repairs
  wrong wires: of the selected nodes, or of all nodes. A card tells you what changed and why. One undo takes
  all of it back.
- **Masks go from node to node by themselves.** A new node takes the masks of the nearest node before it on its
  ground. A node that you put between two nodes hands the masks on to the next node, in the same undo step.
  Auto connect makes the same wires in old projects, and tells you when a new ground stops the masks.
- **No Output.** A node that does not reach an Output has a dashed line and the label "No Output". The build
  does not use such a node.
- **Neon.** Settings > Appearance has the new setting Graph colors. Neon shows the graph and the calculation
  progress in bright colors on a dark background. Standard is the default.
- **A build that cannot fit does not start.** The Build tab and the command line say how much memory the build
  needs, and offer the largest image width and context resolution that fit. On the command line, `--force`
  starts it anyway. This check works on Linux.
- **A build stops before the computer runs out of memory.** A clear message comes, and Resume continues it.
- **Debug mode: performance check.** Five fixed projects show the time of each node, the total and the highest
  memory at 512, 1024 and 2048 px. The results are in the debug report. `terrane bench --check all` runs the
  same check.
- **Debug mode: report after a crash.** If Terrane or a build did not end correctly, Terrane writes a report
  with the last work, the memory, the likely cause and the last log lines. The report stays on your computer.

### Changed

- **The Build tab shows the work from the first second:** the step, the node that runs, the finished nodes and
  the time. Cancel works at once.
- **A build gets more memory.** The preview and the card pictures stop and give their memory back first. They
  continue by themselves when the build ends.
- **A better plan.** The plan of a build gives the needed memory and the time of simulations much better.
- **The preview keeps the last good size** when the next size does not fit into the memory.
- **Faster, with the same results:** Thermal Erosion takes about a sixth of the time (with an area or a
  direction, about half), and Light Bake about half. Hydraulic Erosion and the nodes that find lakes and
  rivers are a little faster. A build that is finer than its simulations runs each simulation fewer times.
- **A muted node lets the masks through.** When you delete a node, the masks go to the next node. In a project
  with a muted node, the maps after it can change.
- **Node cards have a header in the color of their category,** so you see the type of a node quickly.
- **Clearer texts for connections.** The tooltip of a port says what the port is for and what to connect.
  Messages about a missing wire, and the notices of Resource Map (Trees) and Plant Cover (Points), say what to
  do.
- **Less memory for old results.** Terrane kept the results of old changes until half of the computer's memory
  was full. Now it keeps the results of your present graph and at most 8 GB of older ones (an eighth of the
  memory on smaller computers).
- **Less memory after a preview.** Terrane gives the memory that it does not use back to the computer when a
  preview is complete. When little memory is free, this unused memory goes first, and more finished results
  stay ready for your next change.
- **Nodes share a map instead of a copy.** This is so for Output, Water Bodies and the river nodes.
- **More speed from strong graphics cards.** Terrane now gives the card pieces of work that fit its speed. A
  strong card waits less, and a small card still leaves time for the desktop. Results also come back from the
  card on a shorter way.

### Fixed

- The GPU report does not show the name of your home folder any more.
- The debug report hid the names of some nodes. Now it shows them.
- The notice of Settlements about estimated resources now says which output to connect: Masks of Resource Map.
- Tidy layout moves and resizes the frames together with their nodes, in one undo step. Frames stay apart.
- Tidy layout does not put cards on top of each other in a project that you just opened.
- The card pictures of a project that you just opened show at once, and not after the first edit.
- A water wire that you drop on Plant Cover or Habitat Layers goes to Fresh water, not to Wetness.
- A build could start and then fail after some minutes, because its memory limit was too small.
- GPU: a benchmark of an older version is not used any more. A note asks you to run the GPU benchmark again.
- In a container with a memory limit, Terrane does not count cached files as used memory.

## 1.2.7 - 2026-12-31

The name of this update is **First Settlers**. Villages now begin, grow and trade on your land.

### Added

- **Settlements**, a new node: villages and towns begin, grow and trade over the years. Move Years to see
  the first settlers, or the same land 800 years later. People need water, food, firewood, building
  material and good land. When one of them is missing, the others do not help.
- **Put your own villages on the map.** Click Edit places in the Inspector of Settlements, or press T. Click
  the map to add a hamlet, a village, a town or a city. Drag a place to move it, or delete it. You can also
  type how many people live there. All other places stay where they are.
- **Settlements without a history.** Set Places come from to My places only: then you see just the places
  that you put on the map. Set Draw as to Dots to show one round mark for each place. Keep places writes the
  places of this year to your list, so that they stay when the ground changes.
- **Five start levels, from Gatherers to Early machines.** Gatherers live in a few camps without fields. After
  150 years they learn to farm, if the ground is good for fields. Bronze, iron and machines need metals, coal
  and time, and each level gets more food from the same fields.
- **A new look of places on the map.** You can tell a hamlet, a village, a town with its wall and gates, and a
  city with its keep from each other. They are drawn larger than they are. Gatherers live in tents around a
  fire.
- **Towns, boats and roads as layers.** Settlements has the new output Town Layer with only the places. Turn
  Draw towns off, and put Town Layer on the map with Color Layers. The template First Village has the layers
  Roads, Boats and Towns: click the eye of a layer to turn it on or off.
- **The layers of Color Layers have names.** Give each layer its own name in the list.
- **Resource Map**, a new node, shows where people find what they need. Choose one need, or see how good
  each place is in total.
- **Mineral Deposits**, a new node, gives your land rock kinds and rare places with ore, coal and salt.
  Rock and ore are invented from the shape of the land. They are not a map of real ore.
- **Natural Ways**, a new node, finds easy ground, passes, harbours and rivers for boats.
- **Road Network makes trade routes.** Connect Trade Links of Settlements, and Water of Water Bodies to
  Lakes and Rivers. The main routes join the important places, and they go around lakes. Turn Small
  tracks on to see the roads to all villages. Without these wires the roads are as before.
- **Boat routes.** Road Network has the new output Boat Routes: the ways of boats between the places that trade,
  on the sea, on lakes and on wide rivers. Connect Trade Links of Settlements to get them.
- **The template First Village** shows all of this on one coast.
- **The template Volcano Island** shows a volcano in the sea, with lava streams and a lava lake.
- **Four new lessons:** Find a place for a village, From ore to trade routes, Make a volcano, and Make a
  color map. The tour of all nodes has the new chapter Resources and settlements.
- **Salt water and fresh water are apart.** Water Bodies has a new output Salt water: the sea and
  the salt lakes. Fresh water has the rivers and the other lakes.
- **Salt lakes from the climate.** Connect Rainfall, Snowfall and Temperature of Climate to Water
  Bodies. A lake becomes a salt lake when more water evaporates from it in a year than flows into
  it. No river leaves a salt lake. Without these wires all lakes are fresh, as before.
- **Palette Map and Photo Gradient color the water.** Connect Salt water and Fresh water: salt
  water is dark blue, fresh water is light blue. You can change both colors. When you add Palette Map
  after Water Bodies, Terrane connects the wires for you.
- **Water shows its depth in the color image.** Shallow water is light and deep water is dark. Palette
  Map and Photo Gradient have the input Water depth and the setting Full depth. Water Tint has Depth
  Shading and Full Depth.
- Water Tint has the setting Salt lakes.
- **The Inspector names the colors** in the pictures of the four new nodes.
- **The search for nodes finds outputs, too.** Type "firewood", and you find Resource Map.
- CSV and PLY files of points have more columns when the points have more numbers, for example the people
  of a village.

### Changed

- **A clear licence.** Terrane is free to use, for private and for commercial work, and what you make
  with it is yours. This applies to earlier releases too. The source code stays closed: you may read
  it, but you may not sell or distribute the app. See `LICENSE`.
- **The 3D view shows salt water dark blue and fresh water light blue.**
- **The Water layer of the 3D view is on in a new project.** Click Layers to turn it off. A project with a
  saved view keeps its choice.
- **A new Water Tint has light blue rivers and lakes** (Bright Lake; before: Clear and Alpine), so
  that they look different from the sea, and it shows the depth. The water colors of your projects
  do not change. To get the new look, reset the settings Rivers, Lakes and Depth Shading.
- In a color image with Show waves, a salt lake has the color of the sea, but no waves of the open
  sea and no foam.
- When you add Plant Cover after Water Bodies, Terrane connects Masks too. The nodes after it then
  know the water. Your projects do not change.
- **Terrane plans missing nodes faster** in a large graph.

### Fixed

- The header of a PLY point file said that `yaw` is in radians. The values are in degrees, and the
  header says so now.
- Plants and other points stood high above the ground in the 3D view. They stand on it now.

## 1.1.7 - 2026-12-31

The name of this update is **Swift Current**. It makes Terrane faster and steadier, and it needs less
memory. Your terrain does not change.

### Changed

- **The 3D view sends much less data to the graphics card** for each edit: 18 MB in place of 202 MB
  for a preview of 1024 pixels.
- **Climate shows another season or map at once.** Season, Map, Full rain and Full snowfall do not
  run the year again. Other nodes have such parameters, too: Map of Weather State, Incision and Mask
  depth of Hydraulic Erosion and Cut Deepen, Mask depth of Thermal Erosion and Talus Apron, and
  Roughness of Lava Flow.
- **The 3D view shows pictures during a long drag of a slider.** Before, a slow node showed nothing
  until you stopped.
- **Less work while you wait.** While Terrane calculates, it draws its window about 30 times each
  second. The camera stays as smooth as before.

### Fixed

- **Little free memory makes Terrane slower, but does not stop it.** Before, a preview could stop with
  "Not enough memory".
- **All commands of `terrane` look at the free memory**, not only `terrane build`. A memory limit of an
  older control group (version 1) counts, too.
- **GPU memory that is a part of the computer's memory counts as memory.** This is so for graphics
  cards without their own memory.
- **After a reset of the graphics card, Terrane saves your work and starts again with it.** The undo
  history is not kept. After a second reset within ten minutes, Terrane calculates on the CPU.
- **After a crash, Terrane offers your unsaved work at the next start.**
- **"GPU adapter" and "GPU memory budget" in Settings now work for the preview.** If you chose an
  adapter before, the preview now uses it. Another card can give very small differences in the
  result.
- **The 3D view comes to rest when a tile fails.** Before, it could draw without end.

## 1.1.6 - 2026-12-31

The name of this update is **Ember Tide**.

### Added

- **The color image shows the mountains.** Export color image has the switch Show relief. It is on at
  first. It adds light and shade to the image, so that the mountains look high. The natural land
  colors then go from the sea level to the highest ground, as with the range Land heights. A
  range that you set to Manual stays. Turn it off to keep your own colors, or when you use the
  image in a game engine or in Blender. The switch is not available with a map style, with a Map
  Sheet or with colors that have light in them. The project does not change.
- **Waves and foam in the color image.** Export color image has the switch Show waves. It is on at
  first. The image then has waves on the sea and on large lakes, and foam along the coast. The sea,
  the lakes and the rivers also get new blue colors. Turn it off to keep your own water colors, or
  when you want a plain image for a game engine or Blender. Old map, Inverse grey and a Map Sheet
  keep their own water, so the switch is not available with them. The project does not change.
- **Palette Map has the range Land heights.** It gives green plains and white peaks on most maps.
- **The list of palettes shows the colors.** Each palette has a small strip with its colors before its
  name.
- **Volcano**, a new node for a volcano with a real crater: a steep cone, a flat shield, a cinder
  cone or a caldera, with the slopes of real volcanoes. It can have gullies that join on the way
  down, small cones on its sides and a gap in the rim. Its Crater output is a mask of the crater.
- **Lava Flow**, a new node: lava runs out of the crater and down the slopes. The flows split and
  join, get raised edges and stop when they are cold. Lava can also fill the crater. Connect Crater
  of Volcano to Vents; a new Lava Flow after a Volcano does this by itself.
- **Water Bodies** has a new input, **Lava**: no lake or stream lies on the lava, and a crater with a
  lava lake stays dry. A new Water Bodies after a Lava Flow connects it by itself, and so does the
  Water Bodies of a map style.
- **Lava Tint**, a new node that colors the lava: bright near the crater, then a dark crust with
  glowing cracks. A new Lava Tint finds Lava and Heat of Lava Flow by itself. In a color image with
  Show waves the lava stays visible on the water.

### Changed

- The start templates River Valley, Island and Coast, and Imported Heightmap use the range Land
  heights. So do the colors of a new terrain and of an imported height map.

### Fixed

- **Lakes have their true shape.** Hydraulic Erosion put the sand of a river in thin walls through
  the lake. The walls made straight lines, dry holes and a rough shore. Now the sand covers the
  bed of the lake. Lakes in your projects can change a little. An unfinished file build with
  Hydraulic Erosion from an earlier version must start again.
- **Long lists have a scroll bar.** The list of palettes was taller than the window, so you could not
  select the last palettes. Now you can use the mouse wheel, the scroll bar or the arrow keys. The
  menu Presets has a scroll bar, too, when you have many presets.

## 1.1.5 - 2026-12-30

### Changed

- **The mouse help is no longer over the 3D view.** "Drag to orbit, Shift-drag to pan ..." is now in
  the status bar at the bottom, beside "Tool: Navigate". When the bar is too narrow, the tooltip
  of "Tool: Navigate" has it.

### Fixed

- **Terrane no longer fills the memory of the computer.** The results that Terrane keeps could use
  half of all memory, also when other programs needed it. A computer could then stand still until
  Linux stopped Terrane. Now Terrane looks at the free memory four times each second and leaves a
  part free (a fifth of all memory, at most 8 GiB). When the free memory falls below that, Terrane
  drops its oldest results and gives the memory back. A node calculates a dropped result again when
  you need it. A build of files follows the same rule, and so does a start with a memory limit
  (`systemd-run -p MemoryMax=`).

## 1.1.4 - 2026-12-29

### Added

- **One square for each node while a preview calculates**, in the bar beside the Graph and Stack
  tabs, with "52 of 131 nodes". Grey waits, blue calculates now, a finished node has the color of
  its category, and a failed node is red. When the graph is closed or the bar is too narrow, the
  squares are at the bottom of the 3D view. The line at the edge of the 3D view is now only for a
  build of files.
- **Choose where these squares are.** Settings > Appearance > Calculation progress puts them in the
  graph bar (the start value) or in the status bar at the bottom of the window. When that bar is too
  narrow, the squares are over the 3D view. While the graph is maximised and hides the 3D view,
  they are in the graph bar, or over the graph when that bar is too narrow also.
- **See where a wire fits.** While you drag a wire, each port that takes it has a ring. An input
  that has a wire has a ring too when both sources can come together. Ports and cards that do not
  take the wire are weak. A ring on a folded row says that a folded port takes it. A port without
  a ring that is not weak takes the wire in place of the old one, or through a Convert node.
- **A failed node says why on its card.** The last line of the card and the picture give the
  reason in simple words, for example "No Height input", in place of "1 failed" and a text for
  programmers. The tooltip tells what, where, when and why. Click the reason to open "Why it
  failed" beside the card: it adds how to fix it, a button that does it, and Copy details, which
  removes names, folders and file names from the text. It is
  also in the menu of the card, in the Graph menu and in the command palette. The reason goes at
  once when you repair the node.
- **Debug mode** (Help > Debug mode, or `--debug` for one run). A window shows the frame time, the
  slowest nodes, the cache, the memory, the GPU and the last errors, also after you repaired them.
  Terrane also writes a log file. Copy report and Save report... make a text that you can read and
  then send with a problem report. The names, folders and file names that Terrane
  knows or can recognise are removed from the report and the log. Another private name can stay in
  an error text, so read the report before you send it. Terrane sends nothing by itself.
- **A crash leaves a record.** When Terrane stops because of a mistake in the program, it writes
  `crash.log` in `~/.local/state/terrane/logs/`. The file stays on your computer. Names
  are removed from it in the same way. When the system stops Terrane at once, for example because
  the memory is full, there is no file.
- **Deepest cut** in River Channel: the river follows the ground and cuts only its bed, and hollows
  on its way become lakes. A new node starts with 30 m. Rivers in your projects stay as they are:
  0 is the river of older projects. The River Valley template has the new river, and its valley
  falls from the west to the east.
- **Rill depth** in Rill Lines: By pixel cuts deeper on large pixels, as before. In metres keeps the
  depth much more alike in the preview and in the build. A new node starts with In metres. Old
  projects stay on By pixel.
- **A notice for a stretched image.** When the world has another shape than an imported image, the
  Import node says so, and "Fit inside world" keeps the shape of the image in one undo step.

### Changed

- **Terrane starts with About Terrane** in the middle of the window, in place of the Welcome sheet.
  It shows the version, Check for updates and the licences. It closes when you open a document or
  add the first node. The first time it closes, the tutorial offer comes. The Welcome sheet is in
  Help > Welcome, with all its functions. New terrain, open, import and generate are in the File
  menu, and the templates are in the Templates tab.
- **The viewport toolbar is a fixed bar of the main window.** It fills the width at the top of the 3D
  view, with the colour of the other bars and a thin line below. The picture starts below the bar,
  so the bar covers no terrain. The buttons stay where they were.

### Fixed

- **A click is no longer lost when the preview ends at the same moment.** A result could put a
  notice or a menu item above the pressed button. The click then did nothing, or it went to the
  next item. Now a preview result waits until a click is complete, and an open card menu keeps
  its items in place.
- **High mountains no longer get far too much rain** in Climate and Weather State. The air now
  climbs a mountain only as far as its wind can lift it, and the rest goes around. A mountain of
  2,500 m on the equator gets 4,200 mm in a year at its wettest place, not 18,400 mm, and a steep
  coast no longer has a bright ring. Projects with one of these nodes give another result where the
  ground is higher than about 500 m: less rain, less snow and drier rain and snowfall masks. Low
  ground stays about the same. A build of such a project that an older version started must start
  again.
- **A knot of a path keeps a Strength above 1.** The strength is a factor on the height of a Profile
  Sweep. The fields of the Path tool and of the knot table permitted only 0 to 1, and the Path tool
  put a higher value back to 1 when you selected the knot. They now permit 0 to 100.
- The Canopy height of Plant Cover stays at 0 or above when the node has a resolution of its own.
  Before, it went a little below 0 beside the trees. A build of such a project that an older
  version started must start again.
- Import with the Bicubic filter stays between the lowest and the highest value of the image. Before,
  it went past both sides of a hard edge: a block of 0 and 1,000 m gave -79 to 1,154 m. Old projects
  change only at these places. A build of such a project that an older version started must start
  again.
- Mask Split gives a notice for a Key that is not a mask name, for example while you type it, and
  leaves Selected empty. Before, it stopped with an error. A build with such a Key does not start.
- The new Path node of "Assist route" is connected to Route, so the road follows it at once. The
  wire of the old path goes; the old Path node stays. All of it is one undo step.
- A very narrow world, for example 262,144 x 16 px, shows in the 3D view.

## 1.1.3 - 2026-12-29

### Added

- **Tour of all nodes** (Help > Tutorials...). One graph has an example of each node type, in 13
  chapters. A card tells what the node does and what to look for, and shows the ground before and
  after it. "Try" changes a setting. The tour keeps your place.
- **Longer pages in the Node guide.** Each page tells how the node works, what each setting
  changes, and when to use another node.
- **Image size.** A project has one image size, Width x Height in pixels, from 16 to 262,144 px for
  each side, for example 800 x 600 or 8000 x 16000. It is the first row of Landform and Noise, a
  row of the World section, and it replaces the Resolution list of the Build tab (the old sizes are
  in the menu Presets and keep the shape). The world keeps its width in metres, and its depth
  follows the shape of the image. `terrane build` and `terrane plan` use it when you name no profile
  and no `--res`. A project without an image size gives the same result as before.
- **A lesson finds its control.** When the control of a tutorial step is out of view in the
  inspector, the inspector scrolls to it one time.
- **Suggestions under the selected node.** Buttons under the card show the next steps: "Connect
  from:" and "Connect to:" make a wire to a card that is already in the graph, and "Add next:" adds
  a node with its wire. When the graph has no source for a required input, "Connect from:" offers
  a node that the click adds with its wire. A dotted line shows each suggested wire. Hold the pointer over a button to
  see its wire more clearly, or over a port to see the wires of that port only. Each click is one
  undo step. The same entries are in the menu of the card.
- **Filters for the node list.** The Filter button beside the search field finds nodes by graph
  type, function, use, inputs, outputs and needs. After and Before show the nodes that fit the
  selected node, and add a node with its wire. "Ready in this graph" shows the nodes whose
  required inputs have a source. Search words such as `map:3d` or `out:mask` do the same, also in
  quick-add and in the Node guide.
- Every node type now has a next step. Before, some node types had none, for example Plane. An
  Output with a wire offers "Open Build tab".
- **Add missing nodes.** A selected node that needs other nodes says so under its card, for
  example "Missing: Color, Water Depth.", with a button that adds these nodes, connects them and
  gives them good start values, in one undo step. Hold the pointer over the button to see the new
  cards and wires first. A node that is in the graph is used before a new one is added. When two
  nodes are equally good for an input, you choose with "Connect from:". A node that needs a file,
  a path, strokes or towns has a button for that. The command is also in the Graph menu, in the
  menu of the card and in the command palette.
- **Settings > Appearance > Graph > Add missing nodes.** *Ask* shows the button (default).
  *Always* adds the missing nodes together with each new node, in one undo step. *Never* shows
  nothing; the command stays in the menus. `graph.insert` has a new option `add_missing` for
  scripts.
- **A second wire on an input keeps both sources.** Drop a wire on an input that has one, and
  Terrane adds the node that combines them: Layer Stack for shapes and depths, Color Layers for
  colors, Combine Masks for masks. A third wire becomes one more layer of the same
  node. While you hold the wire, a text at the pointer says what the drop does. Under the card you
  can take Replace instead of Combine, and Shift while you drop always replaces. All of this is one
  undo step. From the keyboard: the menu of the card, then "Combine input". A wire that would be
  the same ground once more, or a later step of the same chain, replaces the old wire as before.
- **Combine Masks**, a new node: joins two or more masks into one with Union, Overlap, Subtract or
  Average.
- Coastline Shaper, Coastal Fetch and Pack Ice give a notice when no ground is below the sea level,
  because then they change nothing. Water Bodies gives it only when it also finds no water.
- **Four map templates and four lessons:** Topographic Map, 3D Picture, Weather Map, and Life and
  Civilization. The lesson card shows which nodes the map needs, which are optional and which it
  does not need. "Try without it" takes an optional node out of the map, and "Use it again" brings
  it back. The Node guide shows the part of a node in each type of map.

### Changed

- **Camera View** reads its inputs at 1,024 px for a picture of 1,280 px or less, so Render needs
  much less memory and time (an example of 1,280 x 720 px: 1.4 GB and 25 s, before 6.3 GB and
  118 s). A larger picture reads 2,048 px as before.
- **Eight groups in the node list.** Groups such as "Make ground" and "Erosion and rock" take the
  place of the 20 headings. They are closed at the start. The Node guide has the same groups, and
  all node searches now give the same order.
- The map of the build region has the shape of the world. Before, it was always a square.
- The preview of a world that is more than 4 times as deep as it is wide has fewer pixels.
- When you delete a source or a wire of a Layer Stack, a Color Layers or a Combine Masks node, no
  empty layer stays, and a node of this kind with only one source left goes away when you did not
  change it. A layer that you changed stays a layer, also when the Base is empty then.
- "Paint…" shows in the properties also for a mask that has a wire: what you paint is added to it.
- "Add next:" offers an Output as its last button while the graph has no Output.
- **A new node comes into view with its suggestions.** The graph moves, if necessary, so that you
  see the new card and the buttons under it.
- **The Tutorials window works better with the keyboard.** The first lesson has the focus when the
  window opens, and one press of Up or Down moves one lesson. Before, it moved two.
- A lesson step with a render or an export ends when the file is written, not when the work starts.
  It does not end when the render fails.
- An Output that you add after a color, a mask or points writes that input. Before, it wrote
  Height, which had no wire, and you had to set Write.
- Water Tint no longer takes a height as its Water Depth when you add it after a height node. A
  wire that you pull there still works.
- The Mask of Mask Blend and Gradient Blend gets a wire by itself only from the node in B. Before,
  it could get the mask of the ground in A.
- Hydraulic Erosion gives a notice when Preserve volume lifts the ground by more than 10 % of its
  height range. Output gives a notice when Skirt is on and Mask has a wire.
- A build checks the format, the depth and the tile names of each Output before it calculates the
  terrain.
- The Menu key and Shift+F10 open the menu of the selected card also when the graph does not have
  the keyboard focus, and the menu opens at the card. A pane that you choose with F6 gets these
  keys until you move the pointer.
- The properties hide a setting that has no effect because of another setting, for example Sea level
  of Water Bodies when Sea is not Custom level.

### Fixed

- **One press of Esc does one thing.** Esc closed a window or a menu and also cleared the selection
  of the node. Now it only closes, and the node stays selected.
- A large graph in which many wires leave the same nodes no longer waits for seconds before each
  preview.
- **An empty layer slot no longer moves the layers after it.** When you removed the mask of layer
  2 in Color Layers, the mask of each layer above it moved one layer down, and the last layer
  covered all of the map. The same is correct now in Layer Stack, in Switch and in the splat maps
  of Output: the slot is the number of the layer, of the wire or of the material. A graph without
  an empty slot gives the same result as before.
- A mask that you drop on Layer Masks goes to the highest layer without a mask, as with "Connect
  from:". Before, it could go to a slot without a layer, where it did nothing.
- A build that writes only points no longer stops with "manifest: no layers".
- A world stops at 100,000 km from the origin. Before, the app saved a larger world, and the
  project did not open again.
- **The estimate of a build counts the real pixels.** Before, it counted a square of the longer side
  for a simulation, a mesh or a texture. A long world then showed too much time, memory and disk,
  and the build used fewer cores than possible.
- **A large build uses less memory, and stays close to its budget.** Before, it could use much more
  than the budget, because freed memory did not go back to the system. The estimated peak now also
  counts the results that a build keeps.
- **A color TIFF is always a color file.** With 16-bit or 32-bit float, Output wrote only the red
  channel. A color TIFF now has 8 bits for each channel, like a color PNG.
- The build refuses a color as RAW, and a color or a mask as a mesh. Before, it wrote only one
  channel, without a message.
- **Two Outputs no longer write over each other's files.** When two Outputs give the same file name,
  the build stops before it starts and names the file. Before, one of the files was lost.
- The build gives a notice when an Output writes an input that has no wire.
- More nodes say when a setting or a wire has no effect: Point Stamp without a wire on Shape, Debris
  Settle and Rill Lines on pixels above 64 m, Talus Apron with a Talus angle above its Cliff angle,
  and a mask on a node that has no ground.
- The help texts and the node pages say what the nodes really do. Many said too much about heights,
  limits or inputs.
- A mask stays between 0 and 1 when a node has a resolution of its own. Before, it went a little
  below 0 and above 1 at hard edges. A build of such a project that an older version started must
  start again.
- A program that you build from the source shows the correct version. It said 1.0.0 for each
  version after 1.0.0, and then offered an update that it already had. The packages of the releases
  were correct.

## 1.1.2 - 2026-12-28

### Added

- **Why a node failed.** The properties of a failed node now say why it has no result and how to
  fix it, in plain words. Open "Why it failed" to see what, where, when, why and how to fix.
  "Copy details" copies this text for a problem report. A file name in the message is copied too.
- A node that waits for a failed node now names the first node that failed, and why.
- **Side view for the sea level.** With no node selected, the properties show the terrain from the
  side under **Sea level**. A line shows where the sea level is, with its height and the percentile
  of the terrain below it. Drag the line to set the sea level. The arrow keys move it too.
- **Check for updates in Help > About Terrane.** The button asks for a newer version at any time.

### Changed

- **A new node connects all its inputs that have one clear source.** Before, a new node got one
  wire. Now Palette Map added after Water Bodies also gets the Flow of Hydraulic Erosion, and
  Water Tint added after Palette Map also gets the water depth and the water type. This works for
  every way to add a node: Tab, a wire dropped on an empty place, the Add next buttons, the node
  library and the stack. The node and its wires are one undo step. A message names the connected
  inputs, and the required inputs that you still have to connect.
- Inputs that change the terrain, such as Hardness, Rain and Area, stay open, also when the
  selected node makes a mask. Drag a wire or use an Add next button to connect them. If one of two
  possible sources comes after the other, the later one is used. If not, the input stays open. No
  wire that you made is replaced.
- **Tab connects the new node to the selected node.** Click an empty place in the graph first to
  add a node without wires.
- A wire from Paint Mask to a new Hydraulic Erosion node goes to Area, not to Hardness.
- Each row in the Issues list starts with the name of the node and gives the same reason as the
  properties.

### Fixed

- Nodes do not stay on "Computing" after a preview that failed.
- One missing input gives one row in the Issues list, not two.
- A node that you repair does not keep its old error, also when you view another node.
- A node does not name a failed node any more when you remove the wire between them.
- A node that fails at more than one preview resolution gives one row in the Issues list.
- The message for a preview that cannot run does not show internal text any more.

## 1.1.1 - 2026-12-27

### Added

- **Update check.** When the app starts, it asks GitHub (at most once a day) whether a newer
  version exists, and offers it. Nothing is downloaded before you press **Update**. Update
  downloads the new version, checks its SHA-256 and installs it next to the present one; then
  **Restart** starts it. "Skip this version" and "Later" are there too. A build from source and
  an install in a read-only folder open the release page instead. Help > Check for updates asks at
  any time. Settings > Appearance > Check for updates at start turns the check off. Versions 1.0.0
  and 1.0.1 do not have this check: install a newer version by hand.
- **Browse... in the Reference overlay.** The picture can be chosen in a dialog too.
- **Choose folder... in the Build tab.** The output folder of a build can be chosen in a dialog.

### Changed

- **File dialogs of the desktop.** Open, save, import, export and every folder choice now use the
  file dialog of your desktop (GNOME, KDE and others, through the desktop portal). The app keeps
  working while the dialog is open. When the desktop portal is missing or fails, the app uses its
  own file browser; `TERRANE_FILE_DIALOGS=builtin` always uses it.

### Fixed

- **Tidy layout** does not put wires under the node cards any more. The wires go around the cards,
  also when you move a card.

## 1.0.1 - 2026-12-27

The app did not change. A version tag now builds, tests and publishes the release files on GitHub.

## 1.0.0 - 2026-12-26

Terrane 1.0 is the first release. Terrane is a native Linux desktop app for procedural terrain
design. You build a terrain from nodes: you import a heightmap or generate one, shape it with
erosion, rivers, sand, snow, ice and roads, colour and light it, and export it at sizes from 1K
to 256K. A command-line tool, `terrane`, builds the same projects without a window.

### Highlights

- **Node graph and layer stack.** 103 nodes in 21 packs: landforms, noise, erosion, water,
  sand, snow, ice, surface, colour, climate, render and more. Every parameter has undo.
- **Templates and examples.** 13 templates to start from, and an example project for every node.
- **3D viewport.** The terrain with its colour, flat sea and lake surfaces, contour lines and
  viewport layers.
- **Build and export.** Heightmaps (PNG, TIFF, EXR, RAW), colour and masks (also WebP), meshes
  (OBJ, PLY, GLB), point clouds, SVG paths, splat and normal maps, tile sets, USD scenes and the
  Tempestarium weather simulator format. Large builds run in tiles, and a tiled build gives the same
  pixels as a build in one tile.
- **GPU compute.** Kernels for noise, erosion, snow, sand, light bake and sun shadow. Every
  kernel gives the same result as the CPU within the set tolerance. Without a GPU, everything
  runs on the CPU.
- **Climate.** The Climate and Weather State nodes compute rain, temperature and wind from the
  terrain.
- **Live link to Blender.** File > Live link to Blender sends the terrain of the 3D view to
  Blender on each update. The Blender add-on is in the package, under GPL-3.0-or-later.
- **Learn in the app.** Guided tutorials (first terrain, how nodes work, import and refine,
  colour and render, build a terrain from scratch) and a Node Guide for every node.
- **Generate heightmap.** Make a start heightmap in the app with eleven kinds (from Hills to a
  planet map that wraps east-west), or import an image.
- **Map styles.** Natural, Old map and Inverse grey colour a map in one step, with the new
  nodes Relief Shade and Value Lines. File > Export color image saves the colour output as one
  image.
- **Globe view.** View > Globe (Alt+G) shows a 2:1 planet map on a globe, with a smooth outline,
  no hole at the poles and no crack at the date line.
- **Workspace layout.** The viewport comes first, with a node library, a properties panel and
  a work theme.

### Fixed after the M5 build

- A tiled build gives the same pixels as a build in one tile at the world border.
- A save that ends after you open another file no longer renames the new file.
- The command `terrane eval` with a GPU now reports GPU work that it takes from the cache
  (`gpu_cache_hits`), and the GPU test `stream_mask_gpu` passes again.

### Package

- `terrane-1.0.0-linux-x86_64.tar.gz` with its `.sha256` file: the app, the command-line tool,
  templates, examples, the menu entry, `install.sh`, the licence texts and the Blender add-on
  `share/terrane/blender/terrane_live_link-1.0.0.zip`.
- No AppImage file in this release (the build machine has no `appimagetool`). `packaging/appimage.sh` makes one from the tar.gz (best effort; the tar.gz is the tested package).

### System needs

- Linux on x86-64 with glibc 2.39 or newer (for example Ubuntu 24.04, Debian 13 or Fedora 40).
- X11 or Wayland for the app. The command-line tool needs no window system.
- No GPU is needed. The app draws with Vulkan (a card driver or the software driver lavapipe);
  without Vulkan it uses OpenGL ES and computes on the CPU.
- Memory depends on the graph and the size: from under 1 GiB (a light graph at 4K) to more than
  10 GiB (a light graph at 16K).

### Known issues

- The speed of the GPU kernels on real graphics cards is not measured yet.
- The manual checks with a desktop Blender and with USD tools are not done yet.
- The Water Flow figures and speed table date from before a friction fix.
- The climate nodes do not use the ocean and tide model yet.
- Node warnings show in `terrane eval` and in the app, but not in `terrane build`.
- Memory can go above the budget for long, real node chains; a full 256K build is not proved.
- After Discard changes, a much larger world can open with the old camera (seen once).
- The Blender add-on builds the colour image again on each update, which is slow at 4096 px.
- In the 3D view pane, the Tab key goes to the 3D view first, then to the toolbar items, then to
  the camera gizmo.
- The Preview resolution, Profile and overflow (») menus take a click only on their drawn area,
  not on the full height of the toolbar.
- The UI script `tests/ui/layers.jsonl` does not test an empty layer list.
- On the software GPU, the Globe view takes 1.3 to 1.9 times the frame time of the flat view (target 1.5).

### Licence

Terrane is proprietary software: all rights reserved (`LICENSE`). The Blender add-on in
`tools/blender-addon` is under GPL-3.0-or-later. Third-party components are listed in
`THIRD-PARTY.md`.
