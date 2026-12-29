# 1. Make the first shape

## basic.noise
<!-- guide-page -->
how: The node adds many layers of soft random waves. The first layer makes the large hills. Each next layer is smaller and weaker, and adds detail. The pattern is fixed to places in the world, so it does not move when you change the resolution.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
effect kind: Changes the kind of ground. Ridged gives sharp crests, fBm gives rolling hills, and Billow gives round hills with sharp valleys. Cellular gives cells, Dendritic gives branching valleys, and Gabor and Phasor give stripes.
effect basis: Only when Kind is fBm, Ridged, Billow, Damped ridged or Damped turbulence. Value gives more square shapes. Simplex gives smaller and steeper hills than Gradient with the same Period.
effect period: A higher value makes wider hills, fewer of them, and gentler slopes. A lower value makes many small, steep hills.
effect octaves: Only when Kind is not Cellular. A low value gives smooth ground. More layers add smaller detail and take more time. Above 8 you see almost no change. Dendritic uses at most 6.
effect lacunarity: Only when Kind is not Cellular or Dendritic. A higher value makes each layer much smaller than the one before, so the ground becomes rougher. A low value gives softer ground.
effect roughness: Only when Kind is not Cellular. A low value gives smooth hills. A high value gives many small, steep bumps. With 0 only the largest shapes stay.
effect ridges: Only when Kind is Dendritic. Turns the shape upside down: the branching valleys become branching ridges.
effect direction: Only when Kind is Gabor or Phasor. Turns the stripes. With 0 they run north to south, with 90 they run east to west.
effect anisotropy: Only when Kind is Gabor or Phasor. With 1 the stripes are almost parallel. With 0 they turn every way.
effect bandwidth: Only when Kind is Gabor or Phasor. A low value gives long, regular stripes. A high value gives short, broken pieces.
effect octave_fade: Only when Kind is fBm, Ridged, Billow or Exponential. On removes the smallest bumps from small previews and far views. The full-size result stays almost the same.
effect cell_value: Only when Kind is Cellular. Nearest makes a low point in each cell. Second nearest makes broad, low hills with folds. Edge and Exact edge make high cells with valleys along their borders. The sides are straighter with Exact edge.
effect jitter: Only when Kind is Cellular. With 0 the cells are equal squares. A higher value makes the cells less regular.
effect warp: Bends the pattern. A higher value makes curved, twisted crests. The heights stay about the same. Warp takes more time.
effect amplitude: A higher value makes higher hills and steeper slopes. The real hills use only a part of it: 900 m gave hills with a height difference of about 680 m.
effect base: Moves all of the ground up or down. The shapes do not change.
port height: The hills, in metres. This is the ground for the next nodes.
when: Use it as the first node of most terrains. Use it for hills, foothills or a sea floor. Use it as the Base of a Landform, or as a source of small detail.
not: Do not use it for one mountain at a place that you choose. Landform does that. Do not use it when you have a height picture. Import reads the picture.
similar landform.landform: Makes one large shape at one place.
similar form3d.sphere_noise: Makes noise for a planet map. Its left and right edges join.
similar basic.constant: Gives flat ground without hills.
look: Hills of many sizes cover all of the map.
try kind: billow
try period: 2000
try roughness: 0.7
<!-- /guide-page -->

## landform.landform
<!-- guide-page -->
how: The node draws an outline on the map. Then it builds a side view from the edge to the centre and adds ridges and gullies. Last, it puts the shape on the ground from Base.
effect kind: Changes the shape. Peak, Range, Cone, Tableland, Isle, Dome and Spire go up. Gorge and Basin cut down. Impact makes a crater. Plate Field and Basalt Columns make many flat steps.
effect placement: Move puts the landform at another place. Rotate turns it, which is important for long shapes such as Range and Gorge. Scale makes the outline wider or narrower, but the height stays about the same.
effect size: A higher value makes a wider shape. With the same Height, the slopes become gentler.
effect height: A higher value makes a taller shape with steeper slopes. Gorge and Basin become deeper. A Range usually stays lower than this value: 1,200 m gave a crest of about 910 m.
effect base_level: Moves the landform up or down when Base has no wire. With a Base wire, it changes nothing in Add mode. In Replace mode it still sets the foot of the landform.
effect footprint: Changes the outline seen from above. Capsule and Rounded box fill a little more ground than Ellipse. Custom path needs a wire on Silhouette. Without the wire you get the ellipse.
effect sides: Only when Footprint is Polygon. 3 gives a triangle. A high value is almost an ellipse.
effect corner: Only when Footprint is Rounded box. 0 gives square corners. 1 gives a round outline.
effect irregularity: A higher value makes the outline more ragged and the slopes rougher. 0 gives a clean outline.
effect irregularity_scale: A low value gives many small bumps. A high value gives a few wide bends. You see it best with a high Irregularity.
effect warp_amount: A higher value pushes the shape around, so it looks less regular. With 0 the shape stays straight.
effect warp_scale: A low value gives many small bends. A high value gives a few wide bends. You see it best with a high Warp amount.
effect warp_octaves: More layers give smaller bends inside the large ones. The change is small when Warp amount is low.
effect asymmetry: Moves the top along the long side of the shape. The side that the top moves to becomes steeper. A positive value moves it east when Rotate is 0. A negative value moves it west.
effect twist: Turns the centre more than the edge. A Range becomes an S shape. Negative values turn the other way.
effect profile: Changes the side view. Plateau and Dome give a wide top and steep edges. Spire gives a thin top and a wide, low foot. By kind uses the usual side view of the kind.
effect profile_curve: Only when Profile is Custom curve. The left end is the edge and the right end is the centre. A curve that rises early gives steep edges and a broad top.
effect mode: Add puts the landform on top of the base. Max keeps the higher surface, so only the top comes through high ground. Smooth max does the same with a soft seam. Replace shows the landform and can cut a trench around it. Min keeps the lower surface.
effect skirt: In Replace and Min mode, a higher value makes a wider and softer edge to the base. In Add and Max mode the height does not change, or almost not. The Mask output always gets a wider soft edge.
effect inner_feather: A higher value makes the edge fade inside the outline. A steep cliff, such as on Tableland, becomes a gentle slope. The Mask output becomes smaller.
effect conform: Only with a Base wire, and not in Add mode. A higher value lifts the landform so that it follows the base. With 1, Replace gives almost the same height as Add.
effect roughness: A low value gives smooth slopes. A high value gives deep gullies and more ridges. For Plate Field and Basalt Columns, a high value spreads the levels of the plates more.
effect ridge_sharpness: A higher value gives thinner crests and deeper gullies. For Plate Field and Basalt Columns, the steps become steeper.
effect detail_scale: A low value gives many small ridges. A high value gives a few wide ones. For Plate Field, a low value gives smaller plates.
effect seed: Gives another version of the same landform. A higher value is not better.
port base: The ground that the landform stands on. Without a wire it stands on a flat plane at Base level.
port silhouette: A closed path for the outline. It works only when Footprint is Custom path.
port profile_mask: Makes the landform lower at some places. Black gives a flat foot, white gives the full height.
port fx.mask: Shows the landform only where the mask is white. In the black areas you get the Base. It works only when Base has a wire.
port height: The ground with the landform on it.
port mask: White where the landform is, with a soft edge as wide as Skirt.
port distance: Metres from the edge of the outline. The values are negative inside.
when: Use it for one mountain, island, crater or gorge at a place that you choose. Use more than one, each on the Base of the next, for a group of mountains.
not: Do not use it for hills that cover all of the map. Noise does that. Do not use it for a shape that you want to draw by hand. Sketch Height does that.
similar basic.noise: Makes hills on all of the map, not one shape.
similar paint.sketch_height: You draw the ridges and valleys yourself.
similar path.profile_sweep: Makes a shape along a path that you draw.
look: One large shape stands on the ground. Its slopes have ridges and gullies.
try kind: cone
try height: 2400
try roughness: 0.9
<!-- /guide-page -->

## paint.sketch_height
<!-- guide-page -->
how: You draw strokes with the Paint tool. Each stroke raises, cuts or levels the ground around it. Naturalize then adds ridges to the places that you changed.
effect strokes: The strokes that you draw. Without strokes the ground does not change. Without a Height wire it is then flat.
effect base: Only when Height has no wire. Moves the ground around the strokes up or down. The tops of Ridge strokes stay at the height that you drew.
effect profile: Changes the shape across a stroke. Sharp gives narrow crests. Smooth gives wider, softer ridges. Round gives the broadest tops, and it moves the most ground.
effect naturalize: A higher value adds stronger ridges and gullies to the strokes. With 0 the shapes stay smooth and look drawn. Ground without strokes does not change.
effect detail_size: Only when Naturalize is more than 0. A low value gives many small, steep bumps. A high value gives a few large ones.
effect seed: Only when Naturalize is more than 0. Gives another pattern of ridges on the same strokes. A higher value is not better.
port height: The ground that you draw on. Without a wire you start from flat ground at Base height.
port fx.mask: Shows the strokes only where the mask is white. In the black areas you get the Height input. It works only when Height has a wire.
port height: The ground with your strokes.
when: Use it when you want a ridge or a valley at one exact place. Use it to add one shape to a finished ground.
not: Do not use it for the full terrain of a large map. Noise and Landform need less work. Do not use it to select an area. Paint Mask does that.
similar landform.landform: Makes one large shape from settings, without drawing.
similar path.profile_sweep: Makes a ridge or a cut along a path. You can move the path later.
similar paint.paint_mask: You draw a mask, not a height.
look: The ridges that you drew stand on the ground. Their sides have small ridges.
try profile: round
try naturalize: 1
try detail_size: 150
<!-- /guide-page -->

## landform.plane
<!-- guide-page -->
how: The node makes one flat surface. Tilt lifts one side and lowers the opposite side by the same amount. The height at the centre of the world does not change.
effect level: Moves all of the plane up or down. The slope does not change.
effect tilt: A higher value makes a steeper slope. In a world of 8 km, 6 degrees gives about 850 m from side to side. With 0 the plane is flat.
effect direction: Only when Tilt is more than 0. Sets the high side. 0 is north, 90 is east, 180 is south and 270 is west.
port height: The flat or tilted ground, in metres.
when: Use it to make a coast or a valley floor that goes down to one side. Add it to other ground with Layer Stack or Field Math. Use it as a flat base.
not: Do not use it for hills or mountains. Noise and Landform make those. Do not use it to make existing ground flat. Flatten Area does that.
similar basic.constant: Interchangeable when Tilt is 0. It can also give a mask.
similar basic.noise: Gives ground with hills.
look: The ground is smooth and goes up to one side.
try tilt: 12
try level: 1000
try direction: 180
<!-- /guide-page -->

## form3d.sphere_noise
<!-- guide-page -->
how: The node makes noise on a ball. Then it unrolls the ball to a flat map that fills the world. In this way, the left and right edges join without a seam. Near the north and south edges, the shapes look wider.
effect mode: Smooth gives soft hills. Ridged gives sharp ridges and higher ground. Billow gives round hills and lower ground.
effect period: A higher value makes larger shapes and gentler slopes. A lower value makes many small hills.
effect octaves: With 1 you see only broad, smooth shapes. More layers add small detail. Above 7 the change is very small.
effect gain: A low value gives smooth ground. A high value gives many small, steep bumps. With 0 only the largest shapes stay.
effect lacunarity: A higher value makes each layer much finer, so the ground becomes rougher. A low value gives softer ground.
effect warp: Bends the shapes. A higher value gives long, twisted folds. With 0 there is no bend.
effect amplitude: A higher value makes higher hills and steeper slopes. The real hills use only a part of it: 900 m with Smooth gave a height difference of about 250 m.
effect base: Moves all of the ground up or down. The shapes do not change.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
port height: The ground of the planet map, in metres.
port mask: The same shapes as a mask. Low ground is dark, high ground is light.
when: Use it for a map of a full planet. Use it when the left and right edges must join. Use a world that is two times as wide as it is tall.
not: Do not use it for the ground of a small area. Noise has more kinds of shapes. It does not join the top and bottom edges. Seamless Tile makes a tile for all sides.
similar basic.noise: Makes noise on a flat map. It has more kinds, but its edges do not join.
similar compose.seamless_tile: Makes all sides of a finished terrain join.
look: The shapes at the left edge continue at the right edge.
try mode: ridged
try period: 1000
try gain: 0.8
<!-- /guide-page -->

## import.import
<!-- guide-page -->
how: The node reads a file and puts it on the world. For an image, each pixel becomes a height: a dark pixel is low, a light pixel is high. For a 3D mesh, it looks from above and reads the surface.
effect file: Selects the image or the mesh. Without a file the ground is flat.
effect channel: Only for an image. Selects the part of the image that gives the height. For a gray image, Brightness, Red, Green and Blue give the same result. Alpha gives flat ground when the image has no transparent parts.
effect levels: Only for an image. Black to white uses the full range from Low to High. Darkest to lightest makes a flat, gray image much steeper, because it uses all of the range. Values are metres reads real heights. Use it for EXR, not for a usual PNG, which becomes almost flat.
effect low: The height of black. A higher value lifts the low ground, so the mountains look lower. The highest ground stays.
effect high: The height of white. A higher value makes higher mountains and steeper slopes. A mesh uses it only when Fit is Stretch to world.
effect fit: Stretch to world fills the world and can change the shape. Fit inside world keeps the shape and leaves an empty border. Set width gives the file a width in metres. For a square image in a square world, the first two look the same.
effect width: Only when Fit is Set width. A lower value makes the imported area smaller. The ground around it is at Low.
effect transform: Moves, turns or scales the import after Fit. Empty parts of the world show what Edge gives.
effect edge: Only when the file does not fill the world. Cut gives flat ground at Low, with a steep step at the border. Clamp pulls the border out in long stripes. Mirror and Wrap repeat the image. Wrap can show a seam.
effect filter: You see it only when the image has fewer pixels than the view. Nearest shows square blocks. Bilinear and Bicubic are smooth. Bicubic is the smoothest, but it can go a little above High and below Low.
effect deband: Removes the small steps from an image with few height levels. You see it on gentle slopes: the steps become a smooth ramp. A 16-bit image almost does not change.
effect deband_radius: Only when Deband is not Off. A higher value removes wider steps. When it is much larger than the steps, small bumps can come back.
effect svg_px: Only for an SVG file. A low value gives soft, uneven edges. A high value gives sharp edges and takes more time.
effect up_axis: Only for a mesh. Turns the mesh so that Y points up. Use it when the mesh lies on its side.
effect mesh_transform: Only for a mesh. Turns the mesh before Fit. With Stretch to world, Move and Scale change nothing, because the mesh is fitted again. With the other two Fit values, a higher vertical scale makes the mesh taller.
effect surface: Only for a mesh. Top reads the highest surface. Bottom reads the lowest. Thickness gives the distance between them, so a flat plate has the same height everywhere.
port height: The heights of the file, in metres.
port mask: For an image: black at Low, white at High, and black outside. For a mesh: white where the mesh is, black where it is not.
port color: The colors of the image. A mesh gives white.
when: Use it when you have a height picture, a drawing or a mesh. A 16-bit image is better than an 8-bit image. Put a small Blur after it when you see steps.
not: Do not use it when you have no file. Noise and Landform make ground from settings. Do not use a usual photo as a height: its light parts become mountains.
similar basic.noise: Makes ground without a file.
similar paint.sketch_height: You draw the ground in the app.
similar form3d.terrain_resynthesis: Makes a new terrain from the imported one. It comes after Import.
look: The ground has the same shapes as your picture. Light parts are high.
try high: 2400
try low: 400
<!-- /guide-page -->

## basic.constant
<!-- guide-page -->
how: The node gives the same height and the same mask value at each point. It has no shapes.
effect height: A higher value moves the flat ground up. In a Field Math node with Max, it fills the valleys up to this height.
effect mask: Changes only the Mask output. 1 is white everywhere, 0 is black everywhere, and 0.3 is dark gray.
port height: Flat ground at one height, in metres.
port mask: A mask with one value everywhere.
when: Use it as a sea level or a floor in Field Math. Use its mask to give a node the same strength everywhere.
not: Do not use it for a slope. Plane does that. Do not use it to make only one area flat. Flatten Area does that.
similar landform.plane: Interchangeable for flat ground. It can also tilt the ground.
similar basic.clamp: Limits the height in one node, without Field Math.
look: Flat ground without shapes. In the next node you see where it fills the valleys.
try height: 700
<!-- /guide-page -->

## form3d.pattern
<!-- guide-page -->
how: The node draws one square tile of blocks and repeats it over the world. Each block is high and the joints between the blocks are low. The tiles join without a seam.
effect pattern: Changes the kind of blocks. Masonry, Wood planks and Hex tiles cover the ground with flat blocks. Cells and cracks gives stones with cracks. Studs and Wood rings give round shapes. Stripes gives bands, and Weave gives crossed strands.
effect tile_size: A higher value makes all blocks larger. The height of the blocks stays the same, so the edges look gentler.
effect count: A higher value gives more and smaller blocks. Masonry and Weave use only even numbers: 3 gives the same result as 4.
effect depth: A higher value makes the blocks higher above the joints. The edges become steeper.
effect base: Moves the full pattern up or down. The shapes do not change.
effect groove: A higher value makes wider joints and smaller blocks. With 0 the blocks touch. It changes nothing for Studs.
effect bevel: A higher value makes the block edges wider and rounder. With 0 the edges are sharp and the tops are flat. It changes nothing for Studs.
effect jitter: With 0 all blocks have the same height. With 1 some blocks are very low and others are high.
effect roughness: A higher value adds small bumps to the blocks and the joints. With 0 the surfaces are smooth.
effect seed: Gives other block heights. For Cells and cracks, the stones also change their shape. A higher value is not better.
port height: The pattern as ground, in metres.
port pattern: The pattern as a mask. The joints are black and the tops are light.
port joints: White in the joints, black on the tops. A wider joint gives more white.
when: Use it for walls, floors, paving or a town area. Use Joints as a mask to put color into the joints. Use small blocks only with enough pixels: about 10 for each block.
not: Do not use it for natural ground. The repeat is easy to see. Do not use it to make cracks in existing rock. Rock Joints does that.
similar surface.rock_joints: Cuts joints into ground that you have already.
similar compose.seamless_tile: Makes a tile from a terrain that you have.
look: Rows of equal blocks with low joints between them. The pattern repeats.
try pattern: hex
try tile_size: 4096
try depth: 40
<!-- /guide-page -->

# 2. Combine heights

## basic.frequency_bands
<!-- guide-page -->
how: The node sorts the shapes of the ground by size, from small bumps to large hills. Each band holds one group of sizes. The node makes each band weaker or stronger, and then adds all bands together again.
effect base_scale: Moves all bands to other sizes. A low value changes only small bumps. A high value changes larger hills. You see no change when all weights are 1.
effect bands: Sets how many groups you can change. Shapes larger than the last band stay as they are. A higher value only gives you more weights: the new weights start at 1.
effect band_1: The smallest bumps. 0 removes them, and the ground looks smooth. 3 makes the ground rough and the slopes much steeper.
effect band_2: Only when Bands is 2 or more. Small bumps. 0 makes them weaker, 3 makes them strong and steep.
effect band_3: Only when Bands is 3 or more. Small hills. 0 makes them weaker, 3 makes them higher and steeper.
effect band_4: Only when Bands is 4 or more. Hills of middle size. 0 makes the ground more even, 3 makes higher hills and deeper valleys.
effect band_5: Only when Bands is 5 or more. Larger hills. 0 makes the ground flatter, 3 makes much higher hills and deeper valleys.
effect band_6: Only when Bands is 6 or more. The large hills. 0 takes them away but the small bumps stay. 3 makes the difference between high and low ground much larger.
effect band_7: Only when Bands is 7 or more. Very large shapes. It moves wide areas up or down. The slopes almost do not change.
effect band_8: Only when Bands is 8. The largest shapes. On a small map you see almost no change.
port height: The ground that you want to change.
port mask: Shows the change only where the mask is white. In the black areas the ground stays as it is.
port height: The ground with the changed bands.
port removed: The difference in metres: the input minus the result. Values are negative where the node made the ground higher.
when: Use it to make small bumps weaker and keep the hills. Use it to make large hills higher and keep the detail.
not: Do not use it only to make all of the ground smooth. Blur is simpler. Do not use it to add detail to smooth ground: a weight cannot make a shape that is not there.
similar basic.blur: Makes all small shapes weaker with one setting.
similar surface.fine_detail: Adds new small detail.
similar compose.detail_transfer: Takes the small detail from another terrain.
look: The small bumps change, but the large hills stay at the same place.
try band_1: 3
try band_5: 3
<!-- /guide-page -->

## compose.layer_stack
<!-- guide-page -->
how: The node starts with the ground from Base. Then it puts the layers on it, one after the other. The first layer is the lowest. The Blend mode of each layer tells how it meets the ground below.
effect layers: The list has one entry for each wire. Blend mode: Add raises the ground and Subtract cuts it. Max keeps the higher surface, Min keeps the lower. Replace shows only this layer. Smooth max and Smooth min give a round seam. A higher Smoothness makes this seam wider. Multiply uses the metres of the layer as a factor, so use a very small Z scale with it. Opacity: a low value makes the layer weak. Z scale: 0.5 makes the layer half as high. Z offset moves the layer up or down. Transform moves, turns and scales the layer. Visible off hides the layer. Solo shows only this layer on the Base. Edge sets what you see where a moved layer ends: Mirror and Wrap repeat it, Cut stops it at a sharp line. Name changes nothing in the ground.
effect filter: You see it only on layers that you moved, turned or scaled. Nearest gives small steps on steep edges. Bilinear is a little softer than Bicubic.
port base: The ground below all layers. Without a wire it is 0 m.
port layers: One wire for each layer. The first wire is the bottom layer. This input takes many wires.
port layer_masks: One mask for each layer, in the same order. The layer shows only where its mask is white. This input takes many wires.
port height: All layers together.
port coverage_0: The strength of layer 1: its Opacity, its mask and its Cut edge. Without a mask it is white everywhere, also where the layer is below the ground.
port coverage_1: The strength of layer 2, as for Coverage 1. It is black when there is no layer 2.
port coverage_2: The strength of layer 3. It is black when there is no layer 3.
port coverage_3: The strength of layer 4. It is black when there is no layer 4.
port coverage_4: The strength of layer 5. It is black when there is no layer 5.
port coverage_5: The strength of layer 6. It is black when there is no layer 6.
port coverage_6: The strength of layer 7. It is black when there is no layer 7.
port coverage_7: The strength of layer 8. It is black when there is no layer 8.
when: Use it when you have three or more grounds to put together. Use it when each layer needs its own place, mask or height scale.
not: Do not use it for only two grounds with one simple step. Field Math does that. Do not use it for colors. Color Layers does that.
similar basic.field_math: Interchangeable for two inputs with Add, Subtract, Max or Min.
similar basic.mask_blend: Changes from one ground to another with one mask.
similar compose.gradient_blend: Joins two grounds and hides the height step between them.
look: Each layer adds its shape. Where two layers meet, you see the seam of its Blend mode.
<!-- /guide-page -->

## form3d.terrain_resynthesis
<!-- guide-page -->
how: The node cuts square pieces from the input. It puts them down in rows and selects pieces that fit their neighbors. Then it joins them where they differ least. The result is a new terrain with the same kind of shapes.
effect patch: A low value mixes the terrain more, and you can see long rows of small pieces. A high value keeps large mountains whole.
effect overlap: A low value gives steeper steps at the joins. A high value gives softer joins. Each value also gives another arrangement.
effect feather: A higher value makes the joins softer. You see it mainly when Smooth Joins is off.
effect variety: Lets the node use pieces that fit less well. Each value gives another arrangement. In the tests, the joins stayed equally good.
effect height_matching: With 0 the heights stay in the range of the input. With 1 the pieces move up and down much more. The result can then be far lower or higher than the input.
effect smooth_joins: On bends the pieces so that they meet. Off leaves small, steep steps along the joins, but it is faster.
effect candidates: More places take more time. With very few places, the joins are a little steeper. Each value also gives another arrangement.
effect source_size: With 100 the pieces come from all of the input. A lower value takes them from one part only. The same shapes then come back many times.
effect source_x: Only when Source Size is less than 100. A higher value takes the pieces from a place farther east.
effect source_y: Only when Source Size is less than 100. A higher value takes the pieces from a place farther north.
effect seed: Gives another arrangement of the same pieces. A higher value is not better.
effect sim_res: A higher value takes much more time. It fits the pieces with more detail and gives another arrangement. The fine detail of the ground stays about the same. 0 uses the setting of the build.
port height: The terrain that gives the pieces, for example from Import.
port height: The new terrain.
when: Use it to make more terrain from one good height picture. Use it to get another version of a real place.
not: Do not use it when you must keep the places of the mountains. Variant keeps them. Do not use it on ground with only one mountain: the pieces repeat and you can see it.
similar form3d.variant: Keeps the large layout and changes the detail. It is much faster.
similar basic.noise: Makes new ground without a source picture.
look: The mountains look like those of the input, but they are at other places.
try seed: 3
try patch: 25
try height_matching: 1
<!-- /guide-page -->

## form3d.variant
<!-- guide-page -->
how: The node divides the ground into large shapes and small detail. It bends the large shapes a little. Then it takes the small detail from other places near by and puts it back.
effect warp: A higher value moves and bends the large shapes more. 2,000 m makes twisted ridges. With 0 the large shapes stay at their place.
effect warp_scale: A low value gives many small bends. A high value moves wide areas together. The change is small when Layout warp is low.
effect layout_scale: A low value keeps more of the ground as it is and moves only the smallest bumps. A high value also moves ridges, so the large shapes break up.
effect shift: With 0 each place keeps its own detail. A higher value takes the detail from farther away. The strength of the detail stays about the same.
effect cell: A low value gives small pieces, and the ground looks busy. A high value moves larger pieces of detail together.
effect blend: With 0 you can see hard lines between the pieces. A higher value hides the lines but makes the detail softer.
effect detail: With 0 the detail goes away and the ground is smooth. With 2 the bumps are two times as strong.
effect seed: Gives another variant. A higher value is not better.
port height: The ground that you want to change.
port fx.mask: Shows the variant only where the mask is white. In the black areas the ground stays as it is.
port height: The variant.
when: Use it to make a second version of an imported or drawn terrain. Use it to hide that you used the same picture two times.
not: Do not use it on Noise or Landform to get another version. Change their Seed. Do not use it to move mountains far. Terrain Resynthesis does that.
similar form3d.terrain_resynthesis: Puts the mountains at other places. It is much slower.
similar compose.placement: Moves, turns or scales the full terrain without other changes.
look: The large ridges stay near their place, but the small bumps are different.
try warp: 2000
try detail: 0
try shift: 0
<!-- /guide-page -->

## compose.detail_transfer
<!-- guide-page -->
how: The node takes the small bumps from Source and leaves its large shapes. Then it puts the bumps on Target. The large shapes and the mean height of Target stay.
effect scale: A low value moves only small bumps. A high value also moves larger ridges.
effect mode: Add puts the new detail on the detail that Target has. Replace first makes Target smooth, so you see only the new detail. On a smooth Target the difference is small.
effect gain: A higher value makes the new detail stronger and steeper. With 0 you get Target without change. A negative value turns the detail upside down: ridges become valleys.
effect match_amplitude: With 1 the new detail is as strong as the detail that Target had. On a smooth Target it then almost goes away. With 0 it keeps its own strength.
effect slope_adapt: A higher value puts more detail on steep ground and less on flat ground. High values make some slopes very rough. With 0 the detail is the same everywhere.
port target: The terrain that keeps its large shapes.
port source: The terrain that gives the small detail. Its large shapes and its height are not important.
port height: Target with the detail of Source.
when: Use it to put the rock detail of a real height picture on a landform. Use it when a large shape looks too smooth.
not: Do not use it to add a full mountain. Layer Stack or Field Math does that. Do not use it when you have no source. Fine Detail makes detail without one.
similar surface.fine_detail: Makes new small detail. It needs no second terrain.
similar basic.field_math: Add also brings the large shapes and the height of the second input.
similar basic.frequency_bands: Makes the detail of the same terrain stronger or weaker.
look: The large shape stays, and its slopes get the small ridges of the source.
try gain: 2
try scale: 1000
<!-- /guide-page -->

## basic.wire_point
<!-- guide-page -->
how: The node passes the height on without a change. It is only a dot that holds a wire at one place. It has no settings.
port height: The wire that you want to lead around other nodes.
port height: The same height.
when: Use it to lead a long wire around other nodes. Use it as one clear point from which many wires start.
not: Do not use it when a wire must go across all of the graph. Send and Receive do that without a wire. It does not change the terrain.
similar basic.send: Sends the height to another place in the graph without a wire.
look: The picture is the same before and after this node.
<!-- /guide-page -->

## basic.send
<!-- guide-page -->
how: The node gives its height a name. Each Receive node with the same name gives out this height. No wire crosses the graph.
effect channel: The name of the link. When you change it here, change it in each Receive node also. If not, Receive has no height and the nodes after it stop. Capital letters count: Ground is not the same as ground.
port height: The ground that you want to send.
port height: The same height, for a node that is near.
when: Use it when one ground feeds many parts of a large graph. Use one clear name for each ground.
not: Do not use it for a near node. A wire is easier to follow. Do not use one name for two Send nodes: Receive uses only the first one that you added.
similar basic.receive: The other end of the link. Send needs it.
similar basic.wire_point: Keeps a visible wire, but moves it around other nodes.
look: The picture is the same before and after this node. The Receive node shows it also.
<!-- /guide-page -->

## basic.receive
<!-- guide-page -->
how: The node looks for the Send node with the same name. Then it gives out the height of that node, as if a wire joined them.
effect channel: The name of the Send node to read. With another name you get the ground of another Send node. When no Send node has this name, there is no height and the nodes after it stop. Capital letters count.
port height: Hidden, because the ground comes from the Send node with the same Channel.
port height: The height of that Send node.
when: Use it at the start of a part of a large graph. You can use many Receive nodes for one Send node.
not: Do not use it without a Send node. Do not use it to go back to an earlier node: the app does not let you make a loop.
similar basic.send: The other end of the link. Receive needs it.
similar basic.wire_point: Keeps a visible wire.
look: You see the same ground as at the Send node.
<!-- /guide-page -->

# 3. Change heights

## basic.blur
<!-- guide-page -->
how: The node gives each point the average height of the ground around it. Near ground counts more than ground that is far away.
effect radius: A larger radius removes larger shapes. The tops become lower and the slopes become gentler. A radius of 0 changes nothing. A large radius also takes more time.
port height: The ground that you want to make smooth.
port fx.mask: The ground becomes smooth only where the mask is white. Black areas keep their shape.
port height: The smooth ground.
when: Use it after Import, to remove noise and small steps. Use it to make a soft copy of the ground for a mix.
not: Do not use it to remove only small bumps on flat ground. Deposit Smooth keeps the steep rock. Do not use it to change one size of detail only. Frequency Bands does that. Do not use it last on a finished mountain. It makes all tops lower.
similar surface.deposit_smooth: Makes only the gentle ground smooth.
similar basic.frequency_bands: Changes each size of detail alone.
look: The ridges become round and the highest top becomes lower.
try radius: 1000
<!-- /guide-page -->

## basic.invert
<!-- guide-page -->
how: The node mirrors each height at one level. Ground above the level goes below it, and ground below goes above it. The slopes stay equally steep.
effect around: World height range uses the middle of the world heights as the mirror level. Pivot height uses the level that you set in Pivot.
effect pivot: Only when Around is Pivot height. A higher value moves the whole result up. 100 m more lifts all of the ground by 200 m. The shape stays the same.
port height: The ground to turn upside down.
port fx.mask: Only the white areas turn upside down. Black areas keep their heights. A hard mask edge makes a step.
port height: The ground upside down.
when: Use it to make valleys from the ridges of Noise. Use it to make a basin from a mountain.
not: Do not use it to swap the black and white areas of a mask. Use the Invert setting of the mask node.
similar basic.remap: Also turns the ground upside down when Output Low is higher than Output High. It can also change the height range.
similar compose.placement: A negative Z scale also turns the ground upside down.
look: The sharp ridges are now sharp valleys.
try pivot: 1000
<!-- /guide-page -->

## basic.remap
<!-- guide-page -->
how: The node reads where a height lies between Input Low and Input High. It puts the height at the same place between Output Low and Output High. The curve can change this place.
effect in_min: This height becomes Output Low. A higher value makes the ground lower. With Clamp on, all ground below this height becomes flat.
effect in_max: This height becomes Output High. A lower value makes the ground higher and steeper. With Clamp on, all ground above this height becomes flat.
effect out_min: The new height of the low end. A higher value lifts the low ground most and makes the slopes gentler. A value above Output High turns the ground upside down.
effect out_max: The new height of the high end. A higher value makes the tops higher and the slopes steeper.
effect curve: Shapes the heights between the two ends. A curve below the straight line makes the middle ground lower. A curve above it makes the middle ground higher.
effect clamp: On cuts the result at Output Low and Output High. Off lets heights outside the input range go past these limits. It changes nothing when all heights are in the input range.
port height: The ground with the heights to change.
port fx.mask: The heights change only where the mask is white. Black areas keep their heights.
port height: The ground with the new heights.
when: Use it to set the lowest and the highest height of a terrain. Use it to make low ground flatter with Curve.
not: Do not use it only to cut off tops. Clamp is easier. Do not use it to make only one area higher without a mask.
similar basic.clamp: Cuts the heights outside a range and keeps the other ground.
similar compose.placement: Multiplies and lifts the heights with Z scale and Z offset.
look: The valleys become lower and their sides become gentler, but the pattern stays the same.
try out_max: 1200
try in_max: 800
try out_min: 400
<!-- /guide-page -->

## basic.convert
<!-- guide-page -->
how: The node reads the first input that has a wire. The order is Height, Mask, Scalar, Color. It gives this data as each of the four output kinds.
effect range: World height range uses the lowest and highest height of the world as black and white. Custom uses Low and High. A smaller range gives a mask with more contrast.
effect low: Only when Height Range is Custom. This height becomes black. A higher value makes the mask darker, and all ground below it is black.
effect high: Only when Height Range is Custom. This height becomes white. A lower value makes the mask brighter, and all ground above it is white.
port height: A height to change into a mask, a number or a gray color.
port mask: A mask to change into a height, a number or a gray color. The node uses it only when Height has no wire.
port scalar: Numbers to change. 1 becomes 1 m in the Height output. In the Mask output, all values of 1 or more are white.
port color: A color to change. The node uses only its brightness. It needs that the other three inputs have no wire.
port height: The data as a height. White of a mask becomes the high end of the range. A height input stays the same.
port mask: The data as a mask. Low ground is dark and high ground is bright.
port scalar: The data as numbers. A height gives its metres, and a mask gives 0 to 1.
port color: The data as a gray color.
when: The graph adds it when you connect two kinds that do not fit. Add it yourself to make a soft mask from a height.
not: Do not connect two inputs, because it uses only the first one. Do not use it to select a band of heights. Band Select does that.
similar basic.band_select: Makes a mask of the heights between two limits.
similar datamaps.slope: Makes a mask of the steep ground.
look: The high ground is bright and the low ground is dark in the Mask output.
try high: 600
try low: 400
<!-- /guide-page -->

## basic.mask_blend
<!-- guide-page -->
how: The node shows A where the mask is black and B where the mask is white. Gray areas show a mix of the two heights.
effect strength: A lower value shows less of B. At 0 you see only A. At 0.3 B shows only weakly.
effect invert: On swaps the two areas. B then shows where the mask is black.
port a: The ground in the black areas of the mask.
port b: The ground in the white areas of the mask.
port mask: Decides where B shows. A soft edge makes a soft change from A to B.
port height: The mixed ground.
when: Use it to put another kind of ground in one area. Use it with a soft mask and with two heights that are almost equally high.
not: Do not use it with a hard mask when A and B have different heights. You then see a wall at the edge.
similar compose.gradient_blend: Joins the two heights without a wall at the edge.
similar compose.layer_stack: Combines more than two heights, each with its own mask.
similar basic.field_math: Combines two heights without a mask.
look: You see the soft ground in the black areas and the valleys in the white areas.
try strength: 0.3
try invert: true
<!-- /guide-page -->

## compose.gradient_blend
<!-- guide-page -->
how: The node keeps A where the mask is black. It uses the slopes of B where the mask is white. Then it moves B up or down until B meets A at the edge.
effect sim_res: The size of the grid that joins the slopes. A low value is less exact near the mask edge. The change is small. 0 uses the setting of the build.
port a: The ground to keep.
port b: The ground to put in. Its shape stays, but its height can change by hundreds of metres.
port mask: B goes where the mask is white.
port height: The joined ground, without a wall at the edge of the mask.
when: Use it to put a mountain into other ground. Use it in place of Mask Blend when you see a wall at the edge.
not: Do not use it when B must keep its exact heights. Do not use it for two heights that already meet. Mask Blend is faster.
similar basic.mask_blend: Keeps the exact heights of B, but a hard mask edge can make a wall.
similar compose.layer_stack: Puts many heights together and can move each one.
look: Compare it with Mask Blend. The join has no step, and the parts from B have another height.
try sim_res: 16
<!-- /guide-page -->

## basic.field_math
<!-- guide-page -->
how: The node takes the height of A and the value of B at each point. The operation makes one new height from the two values.
effect operation: Add puts B on top of A, and Subtract cuts B out of A. Max keeps the higher one, and Min keeps the lower one. The Smooth types make a round seam. Average gives the middle of the two. Difference gives the distance between them. Multiply is for small values of B, such as a mask.
effect b_value: The value for B when B has no wire. With Add, 500 lifts all of the ground by 500 m. With Multiply, 0.5 makes the ground half as high. With a wire on B it changes nothing.
effect smoothness: Only when Operation is Smooth Max or Smooth Min. A higher value makes the seam wider and rounder. With Smooth Max it also lifts the ground near the seam. 0 gives a sharp seam.
port a: The main ground.
port b: The second height, a mask or numbers. A mask adds 1 m at most with Add, so use it with Multiply.
port fx.mask: The operation works only where the mask is white. Black areas show A.
port height: The combined ground.
when: Use it to put hills on a landform with Add. Use it to put a mountain on a plain with Smooth Max.
not: Do not use Multiply with two heights. The result is then thousands of times too high. Do not use it for more than two heights.
similar compose.layer_stack: Combines many heights in one node.
similar basic.mask_blend: A mask decides which height shows.
similar basic.clamp: Keeps the ground between two fixed levels.
look: The low ground becomes flat at 20 m. The seam to the hills is round.
try operation: min
try smoothness: 400
<!-- /guide-page -->

## basic.clamp
<!-- guide-page -->
how: The node lifts all ground below Low to Low. It cuts all ground above High down to High. The ground between the two stays the same.
effect low: A higher value fills more of the low ground and makes it flat. A value below the lowest ground changes nothing.
effect high: A lower value cuts more of the tops and makes them flat. A value above the highest ground changes nothing. When High is lower than Low, the node swaps the two.
effect smoothness: A higher value makes the edges of the cut round. The ground near Low rises and the ground near High becomes lower. 0 gives a sharp edge.
port height: The ground to cut.
port fx.mask: The node cuts and fills only where the mask is white.
port height: The ground between Low and High.
when: Use it to make flat tops, such as a table mountain. Use it to fill deep holes.
not: Do not use it to fit all heights into a range. Remap keeps the shapes. Do not use it for steps on a slope.
similar basic.remap: Moves all heights into a new range and keeps the shapes.
similar surface.step_terraces: Cuts the slopes into many flat steps.
look: The highest tops are flat at 900 m.
try high: 400
try low: 200
try smoothness: 300
<!-- /guide-page -->

## compose.cliff_boost
<!-- guide-page -->
how: The node finds the slopes that are steeper than the threshold. It makes them steeper by the gain. Then it makes new ground from all slopes and keeps the mean height.
effect threshold: A lower value makes more slopes steeper, so the height differences grow. A value above the steepest slope changes nothing.
effect gain: A higher value makes the cliffs steeper, the tops higher and the low ground lower. 1 changes nothing. A value below 1 makes the steep slopes gentler.
effect softness: A higher value also makes the slopes a little below the threshold steeper. The change then starts more softly. 0 changes only the slopes above the threshold.
effect sim_res: The size of the grid that finds the slopes. A higher value also finds narrow cliffs. A very low value misses them, so almost nothing changes. 0 uses the setting of the build.
port height: The ground with slopes that must become cliffs.
port fx.mask: You see the change only where the mask is white.
port height: The ground with steeper cliffs.
when: Use it before the erosion to make strong cliffs from normal slopes. Use a gain below 1 to make steep ground gentler.
not: Do not use it on flat ground, because no slope is steep enough. Do not use a high gain when the tops must keep their height.
similar surface.rock_layers: Cuts cliffs in layers at many heights and keeps the average height.
similar compose.placement: Z scale makes all slopes steeper, not only the steep ones.
look: The steep sides become steeper and the tops become higher. The gentle ground keeps its shape.
try gain: 4
try threshold: 10
<!-- /guide-page -->

## compose.placement
<!-- guide-page -->
how: The node changes the size of the input, turns it and then moves it. The centre of the world is the centre of the turn. All inputs move together.
effect transform: Moves the picture, turns it and changes its size. A scale below 1 makes the shape smaller and its sides steeper. The heights stay the same.
effect z_scale: Multiplies the heights. 2 makes the ground two times as high and steeper. 0 makes it flat. A negative value turns it upside down. It does not change masks.
effect z_offset: Lifts the ground by this value. A negative value lowers it. The shape stays the same. It does not change masks.
effect edge: Decides what shows where the moved picture has no data. Extend continues the input. Clamp pulls the edge out into long lines. Mirror and Wrap repeat the world, and Wrap can show a seam. Cut leaves the area at 0.
effect filter: Decides how smooth the moved picture is. Nearest shows small steps. Bilinear and Bicubic are smooth, and they look almost the same.
port height: The ground to move.
port mask: A mask to move with the ground.
port scalar: A map of numbers to move with the ground.
port color: A color map to move with the ground.
port height: The moved ground. Z scale and Z offset change only this output.
port mask: The moved mask.
port scalar: The moved numbers.
port color: The moved color map.
when: Use it to put a mountain in another place or to turn it. Connect the ground and its mask together, so that they stay in line.
not: Do not use it for a Landform only. Landform has its own position settings. Do not use Cut when the ground at the edge is high, because you see a wall.
similar compose.layer_stack: Moves each layer and also combines the layers.
similar basic.remap: Changes only the heights.
look: The ground is turned by 30 degrees and moved to the side.
try z_scale: 2
try z_offset: 300
try edge: cut
<!-- /guide-page -->

## compose.point_stamp
<!-- guide-page -->
how: The node puts the same shape on the ground at many points. The points come from Points or from Path. Without these wires the node makes its own points.
effect shape: Crater makes a round hole with a high rim. Cone, Dome and Island make hills. Island has the flattest foot. Input uses the shape from the Shape input. Without that wire, Input makes no stamps.
effect blend: Decides the height where stamps overlap. Max keeps the highest and deepest parts, so you see a sharp line between two stamps. Add puts the stamps on top of each other. Stamps that do not touch look the same.
effect radius: A higher value makes each stamp wider and its sides gentler. Large stamps overlap when Radius is near Spacing.
effect height: Only when Shape is not Input. A higher value makes higher hills or deeper craters. A negative value makes hollows from hills and hills from craters.
effect spacing: A higher value gives fewer stamps with more space between them. It works for the node's own points and for Path. It changes nothing when only Points has a wire.
effect size_variation: A higher value makes many stamps smaller. 0 gives all stamps the full size. It changes nothing when only Points has a wire.
effect seed: Another value puts the stamps in other places and gives them other sizes. With Path only the sizes change. It changes nothing when only Points has a wire.
effect source: Only when Shape is Input. Selects the part of the Shape input that the node copies. When this part is empty, the stamps are also empty.
port height: The ground below the stamps. Without a wire the ground is at 0 m.
port points: Puts one stamp on each point. The size of the point multiplies Radius and Height. For points with a size in metres, use a very small Radius and Height.
port path: Puts a stamp along the line at each Spacing.
port shape: The height to copy. The node uses it only when Shape is Input. The copy is round, so the height must be 0 at the edge of the circle.
port fx.mask: The stamps show only where the mask is white.
port height: The ground with the stamps.
when: Use it for a field of craters, small hills or islands. Use it with Path for a chain of hills.
not: Do not use it for one large mountain. Landform is better. Do not use it for rocks and stones.
similar life.rock_scatter: Puts rocks on the ground.
similar compose.placement: Moves one shape to one place.
similar rock.rock_masses: Puts large rocks with flat sides on the ground.
look: Round craters with a high rim, at least 4 km apart.
try shape: dome
try spacing: 2000
try radius: 2000
<!-- /guide-page -->

## compose.seamless_tile
<!-- guide-page -->
how: The node replaces the ground near each edge with a moved copy of the same ground. After that, the left edge fits the right edge and the top edge fits the bottom edge. The middle stays the same.
effect mode: Cross-fade mixes the two grounds, so the border looks softer. Best cut joins them along a line where they are almost the same. It keeps the sharp ridges near the border.
effect border: A higher value changes more of the ground and hides the join better. A low value keeps more ground, but the slopes in the border become steep.
effect feather: Only when Mode is Best cut. A higher value makes the join soft. A low value shows the line as a thin steep step.
effect sim_res: The size of the grid that finds the line of Best cut. Another value can move the line. With Cross-fade you see almost no change. 0 uses the setting of the build.
port height: The ground that must repeat.
port mask: A mask that must repeat. It gets the same join as the ground.
port scalar: A map of numbers that must repeat.
port color: A color map that must repeat. It gets the same join as the ground.
port height: The ground that repeats without a seam.
port mask: The mask that repeats without a seam.
port scalar: The numbers that repeat without a seam.
port color: The color map that repeats without a seam.
when: Use it for a game tile or for a texture that repeats. Put it at the end, after the erosion.
not: Do not use it for one island or one mountain, because it copies the middle to the edges. Do not put it before nodes that change the edges.
similar form3d.pattern: Makes a pattern, such as bricks, that already repeats.
look: Parts of the ground from the middle now show near the edges.
try mode: cross_fade
try border: 40
try feather: 2
<!-- /guide-page -->

# 4. Select areas with masks

## basic.band_select
<!-- guide-page -->
how: The node reads the height or the slope of each point. A point between the low and high limit becomes white. Other points become black, with a soft edge between them.
effect by: Height selects the ground by metres. Slope selects it by steepness and uses the slope settings.
effect low: Only when Select By is Height. A higher value removes the low ground from the selection.
effect high: Only when Select By is Height. A higher value adds higher ground to the selection. When it is lower than Low, the node swaps the two.
effect falloff: Only when Select By is Height. A higher value makes a wider soft edge outside the band. 0 gives a hard edge.
effect low_slope: Only when Select By is Slope. A higher value removes the gentle ground from the selection.
effect high_slope: Only when Select By is Slope. A lower value removes the steep ground from the selection. When it is above the steepest slope, it changes nothing.
effect slope_falloff: Only when Select By is Slope. A higher value adds more gray ground around the band. 0 gives a hard edge.
effect invert: On makes the band black and all other ground white.
port height: The ground that the node measures.
port mask: White where the ground is in the band.
when: Use it to select a beach, a tree line or the peaks. Use Slope to select the flat ground for fields and towns.
not: Do not use it for an area that you want to draw. Paint Mask does that. Do not use it for a slow change from black to white over the full height. Convert does that.
similar datamaps.slope: Makes a soft mask that becomes brighter on steeper ground.
similar basic.convert: Makes a gray mask from all heights.
similar datamaps.feature_select: Selects valleys, bumps and other shapes.
look: The ground between 300 m and 900 m is white.
try by: slope
try low: 100
try falloff: 300
<!-- /guide-page -->

## basic.mask_morphology
<!-- guide-page -->
how: The node first makes the mask only black and white. Then it moves the edge of the white areas out or in. Open and Close do both, one after the other.
effect operation: Grow makes the white areas larger, and Shrink makes them smaller. Open removes small white parts. Close fills small holes and gaps. Top-hat (bright) shows only the parts that Open removes. Top-hat (dark) shows only the gaps that Close fills.
effect radius: A higher value moves the edge more. Open then removes larger parts, and Close fills larger holes. At 0 the edge does not move.
effect threshold: A higher value counts less of the gray edge as white, so the areas are smaller. At 0 the full map counts as white.
effect feather: A higher value makes the edge softer. With Grow the soft edge is outside the white area. With Shrink it stays inside the first mask. 0 gives a hard edge.
port mask: The mask to change.
port mask: The changed mask.
when: Use Grow to make a wide bank from a river mask. Use Open to remove small spots, and Close to fill holes.
not: Do not use it on a mask with useful gray values, because it makes them black or white. Do not use it to remove areas by their size in km². Mask Regions does that.
similar basic.mask_regions: Removes full areas by their size and does not move the edges.
look: The thin white parts are gone. The large white areas stay.
try operation: close
try radius: 600
<!-- /guide-page -->

## basic.mask_regions
<!-- guide-page -->
how: The node finds each white area that has no contact with the other areas. It measures the size of each area. Then it keeps, removes or draws the areas.
effect mode: Remove small areas makes the small areas black. Keep largest areas keeps only the largest ones. Skeleton draws a thin line in the middle of each area. Centre distance makes a soft slope from a dark edge to a white middle line.
effect threshold: A higher value counts less of the gray edge as part of an area. The kept areas become slightly smaller.
effect min_area: Only when Mode is Remove small areas. A higher value removes larger areas. 0 removes nothing.
effect keep_count: Only when Mode is Keep largest areas. A higher value keeps more areas. When the number is higher than the number of areas, all areas stay.
effect sim_res: The size of the grid that finds the areas. With Skeleton, a higher value gives a thinner line with more small branches. A low value gives a thick, simple line. The other modes change only a little. 0 uses the setting of the build.
port mask: The mask with the areas.
port mask: The areas that stay, or the lines that the node draws.
when: Use it to keep only the main island. Use it to remove small spots from a lake mask. Use Skeleton to find the middle line of a valley mask.
not: Do not use it to make the edges round or wider. Mask Morphology does that.
similar basic.mask_morphology: Moves the edges and removes thin parts.
similar datamaps.drainage_metrics: Finds where water collects. Use it for streams.
look: Only one white area is left.
try mode: centre_distance
try keep_count: 3
<!-- /guide-page -->

## datamaps.slope
<!-- guide-page -->
how: The node compares the height of each point with the points next to it. A large difference is a steep slope. Steep ground becomes bright and flat ground becomes dark.
effect scale: Makes the ground smooth before the node measures it. A higher value ignores small bumps. The measured slopes are then gentler, so the mask becomes darker.
effect low: A higher value makes more of the gentle ground fully black. It changes only the Mask output.
effect high: A lower value makes more of the ground fully white. A higher value makes the mask darker. When it is not above Low, the mask has a hard edge at Low.
port height: The ground that the node measures.
port mask: White on steep ground and black on flat ground.
port slope: The slope of each point in degrees. Low and High do not change it.
when: Use it to put rock on steep ground. Use it to make erosion work only on the cliffs.
not: Do not use it to select only the slopes between two limits. Band Select does that. Do not connect the Slope output to a mask input. All ground of 1 degree or more is then white.
similar basic.band_select: Selects the slopes between two limits.
similar datamaps.curvature: Shows crests and hollows, not steepness.
look: The mountain sides are white and the flat ground is black.
try high: 60
try low: 25
try scale: 500
<!-- /guide-page -->

## datamaps.curvature
<!-- guide-page -->
how: The node measures how the ground bends at each point. A crest bends down on its sides. A hollow bends up on its sides. The tighter the bend, the stronger the mask.
effect kind: General measures the bend in all directions. Profile measures it only down the slope, and Plan measures it only across the slope. Each one makes other lines bright and dark.
effect scale: Makes the ground smooth before the node measures it. A higher value shows only the large crests and hollows, and the mask becomes weaker. At 0 each small bump shows.
effect select: Both shows crests dark, hollows bright and flat ground gray. Convex shows only the crests in white. Concave shows only the hollows in white.
effect radius: A higher value also shows gentle bends, so more of the map is black or white. A lower value shows only the sharpest bends. It changes only the Mask output.
effect scales: A higher value also measures larger shapes. Small lines become weaker and large ridges and valleys become clearer. It uses more sizes only when Scale is above 0.
port height: The ground that the node measures.
port mask: Shows the crests, the hollows or both. Show decides which.
port curvature: The bend as a number. It is positive in hollows and negative on crests.
when: Use it to put light color on ridges or dark color in hollows. Use it to find the places where soil collects.
not: Do not use it to find steep ground. Slope does that. Do not use it on ground with noise when Scale is 0.
similar datamaps.feature_select: Selects the full valley floor, not only the bend.
similar datamaps.occlusion: Makes deep valleys and the feet of cliffs dark.
look: The crests of the mountains are white.
try select: concave
try radius: 300
try scales: 4
<!-- /guide-page -->

## datamaps.feature_select
<!-- guide-page -->
how: The node makes the ground smooth, so that small bumps do not count. Then it looks for one kind of shape. White shows where the ground has this shape.
effect mode: Valley selects low, gentle valley floors. Blob selects round bumps or pits. Facing slope selects the slopes that face a point. Seam selects where two heights are almost equal. Soil and rock makes soil white and rock black.
effect radius: Only when Mode is not Seam. A higher value selects fewer and larger areas. A low value shows many small spots.
effect scales: Only when Mode is Valley or Soil and rock. A higher value also finds wide valleys. Small spots join to larger areas.
effect threshold: Only when Mode is Valley, Blob or Soil and rock. For Valley and Blob, a higher value needs a stronger bend, so the mask becomes darker. For Soil and rock, a higher value adds more soil on ground that bends a little.
effect max_slope: Only when Mode is Valley or Soil and rock. A higher value also selects steeper ground. A low value keeps only the flattest ground.
effect dark: Only when Mode is Blob. Off selects bumps. On selects pits and hollows.
effect point: Only when Mode is Facing slope. Moves the point that the slopes face. Other slopes then become white.
effect away: Only when Mode is Facing slope. Off selects slopes that face the point. On selects slopes that face away from the point.
effect min_slope: Only when Mode is Facing slope. A higher value makes the gentle slopes darker. Only steep slopes stay bright.
effect tolerance: Only when Mode is Seam. A higher value makes the white line along the seam wider.
port height: The ground in which the node looks for shapes.
port b: The second height for Seam. The other modes do not use it. Seam without this wire gives a black mask and a notice.
port mask: White where the ground has the selected shape. In Soil and rock, white is soil.
when: Use Valley for grass and trees on valley floors. Use Soil and rock to give two materials their places. Use Seam to hide the join of two heights.
not: Do not use it to select ground by height. Band Select does that. Do not use it to find rivers. Water Flow does that.
similar datamaps.curvature: Shows each bend, also on steep ground.
similar datamaps.landform_classes: Gives each point one of ten names, such as Ridge or Valley.
similar basic.band_select: Selects by height or slope only.
look: The valley floors and other low, gentle ground are white.
try mode: soil_and_rock
try radius: 1000
try max_slope: 10
<!-- /guide-page -->

## paint.paint_mask
<!-- guide-page -->
how: You paint an area on the ground with the Paint tool. The painted area becomes white. The node keeps your strokes, so they stay sharp in a large build.
effect strokes: The strokes that you paint. More strokes add more white area, and Erase makes it black again. With no strokes the full mask is black.
effect feather: A higher value makes the edge wider and softer. A narrow stroke then also becomes gray in its middle. 0 keeps the strokes as you painted them.
effect invert: On makes the painted area black and all other ground white.
effect bake_res: The size that the button Flatten strokes uses. The mask does not change until you use this button.
port mask: White where you painted. Connect it to the Mask or Area input of another node.
when: Use it when you want to select an exact place by hand. Use it to make erosion, color or plants work in one area only.
not: Do not use it for areas that must follow the ground after a change. Band Select and Slope find these areas again.
similar basic.band_select: Selects an area by height or slope. You do not paint.
similar path.region_mask: Makes a mask from a closed line.
similar paint.sketch_height: You paint heights, not a mask.
look: Three painted strokes with a soft edge.
try feather: 2000
try invert: true
<!-- /guide-page -->

# 5. Draw paths and areas

## path.path
<!-- guide-page -->
how: The node keeps the lines that you draw in the 3D view. A line is a row of points with straight or curved parts between them. Each point also has a width, a strength and an optional height. Other nodes read these values.
effect paths: Holds your lines. When you move, add or remove a point, all nodes after this one change. The width of a point makes a shape of Profile Sweep wider there. The strength makes it higher.
effect closed: As drawn keeps each line as you made it. All open removes the last part that joins the end to the start. Region Mask then gives an empty mask. All closed joins the two ends of each line, so an open line also becomes an area.
port path: More lines from another node. You do not need it. They come after your own lines.
port path: All lines, for a node that uses them.
when: Use it when you want to decide the place of a river, a ridge, a road or an area. Use closed lines for areas and contour lines.
not: Do not use it when you want to paint a soft area by hand. Paint Mask does that. A Path alone does not change the ground. Another node must read it.
similar paint.paint_mask: You paint an area with a brush. You do not draw its edge.
similar paint.sketch_height: You draw ridges and valleys, and the node makes the ground itself.
look: Lines with points on them. They have no height until another node uses them.
try closed: open
<!-- /guide-page -->

## path.contour_surface
<!-- guide-page -->
how: The node reads the height of each line. Then it fills the ground between the lines with a smooth surface that goes through all of them. Outside the outer line the ground stays level.
effect base_level: Only when the points of the lines have no height. Moves all of the shape up or down. The first line gets this height.
effect interval: Only when the points of the lines have no height. Each next line is higher by this value, so a higher value makes a taller and steeper hill. A value below 0 makes a hole. 0 gives flat ground.
effect iterations: You see almost no change. A low value moves the ground by less than 1 m on average. A very high value makes the node much slower.
effect sim_res: A low value makes a rough surface near the lines, and a small hill can lose tens of metres. A higher value gives cleaner slopes and takes more time.
port contours: The lines that the ground goes through. The order of the lines decides the heights when the points have no height. One single point makes a peak.
port height: The ground through the lines.
when: Use it to copy the contour lines of a paper map. Use it to make a hill with an exact height at an exact place.
not: Do not use it for a natural mountain with ridges. Landform and Sketch Height do that. Its slopes are smooth, so add rock or erosion after it.
similar paint.sketch_height: Makes ground from drawn ridges and valleys.
similar landform.landform: Makes a mountain from a size and a height. You draw nothing.
look: A smooth hill with a small bend in the slope at each line. The top inside the last line is flat.
try sim_res: 64
<!-- /guide-page -->

## path.path_resample
<!-- guide-page -->
how: The node walks along each line and puts new points at equal distances. The width, the strength and the height of the old points change evenly between them.
effect mode: Spacing puts a point after each fixed distance. Count gives each line the same number of points, short or long.
effect spacing: Only when Mode is Spacing. A lower value gives more points, and the line keeps its shape. A higher value gives few points and cuts the corners.
effect count: Only when Mode is Count. A higher number keeps the shape of the line better. A low number makes a simple line with long straight parts.
port path: The lines that get new points.
port path: The same lines with points at equal distances.
when: Use it before Path Offset, when the points of a drawn line are not regular. Use a large distance to make a line simpler.
not: Do not use it to make a line more natural. Path Roughen does that. You do not need it before Region Mask or Distance Field.
similar path.path_roughen: Also adds points, but moves them to the side.
look: The line stays at the same place. Only its points move.
try spacing: 300
try mode: count
<!-- /guide-page -->

## path.path_roughen
<!-- guide-page -->
how: Fractal splits each part of the line in two, again and again. Each new point moves a little to the side. Meander moves the line left and right in soft bends. The two ends of an open line stay at their places.
effect mode: Fractal gives a rough, jagged line, as a rocky shore. Meander gives soft bends, as a river.
effect roughness: Only when Mode is Fractal. A low value gives an almost straight line. A high value gives a wild line: with 0.8 the test line became almost six times as long. 0 changes nothing.
effect levels: Only when Mode is Fractal. More levels add smaller bends. The line does not go farther to the side. A high value makes thousands of points.
effect spacing: Only when Mode is Fractal. A higher value makes larger bumps that go farther to the side. A low value keeps the line close to the drawn line.
effect wavelength: Only when Mode is Meander. A higher value makes fewer and longer bends. A lower value makes many bends close together.
effect amplitude: Only when Mode is Meander. A higher value makes wider bends and a longer line. 0 changes nothing.
effect variation: Only when Mode is Meander. With 0 all bends are almost the same. With 1 some bends are short and others are long and wide.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
port path: The line that you want to change.
port path: The line with bends. It does not cross itself.
when: Use it after Path, when you want a natural river or shore from a few points. Put it before Profile Sweep or Distance Field.
not: Do not use it for the edge of a building area or a straight road. Do not use it when the line must stay exactly where you drew it.
similar path.path_resample: Gives regular points, but adds no bends.
look: The straight line now has bends. Its two ends did not move.
try amplitude: 800
try wavelength: 1200
<!-- /guide-page -->

## path.profile_sweep
<!-- guide-page -->
how: The node measures how far each point of the ground is from the line. From this distance it reads the height in a side view, the cross-section. Then it joins this shape with the base. The width and the strength of each point change the shape along the line.
effect shape: Changes the side view. Ridge has soft edges. Round is broad with steep edges. Flat top has a level top. V has straight sides and a sharp top. Custom uses your curve.
effect profile: Only when Cross-section is Custom curve. The left end is the line, and the right end is the edge. The curve at the start is low at the line and high at the edge. It makes a groove between two walls. A curve that is high at the left makes a ridge.
effect width: A higher value makes a wider shape with gentler sides. It is the distance from the line to one edge, so the full shape is two times as wide.
effect height: A higher value makes a taller shape with steeper sides. A value below 0 cuts a valley.
effect level: Only when Blend is not Add. Sets the height of the line when its points have no height. With Max you see the shape only where it is higher than the ground. With Min you see it only where it is lower.
effect caps: Only for open lines. Round gives round ends. Flat cuts the ends off straight. Taper makes the ends narrow.
effect taper: Only when End caps is Taper. A higher value makes long, pointed ends. A value smaller than Width still looks cut off.
effect mode: Add puts the shape on the ground and follows its hills. Max keeps the higher surface. Min keeps the lower surface, for a cut. Smooth max is Max with a soft seam. Replace shows only the shape, often with a wall at its edge.
effect smooth: Only when Blend is Smooth max. A higher value gives a wider, softer seam, and lifts the ground near the seam.
port base: The ground that gets the shape. Without a wire the shape stands on flat ground at 0 m.
port path: The line that the shape follows.
port fx.mask: The shape shows only where the mask is white. Black areas keep the base.
port height: The ground with the ridge or the valley.
port mask: White where the shape is. Use it for color or for a different surface. The mask at Mask does not cut this output.
when: Use it to make one ridge, dam or valley at a place that you choose. Use Add to follow the hills. Use Replace for a wall or a dam with an exact height.
not: Do not use it for a natural river that must flow down. River Channel does that. Do not use it for a full mountain. Landform is better.
similar water.river_channel: Cuts a river bed and its valley.
similar route.route_grade: Makes the ground level under a road.
similar path.contour_surface: Also makes ground from lines, but fills the ground between them.
look: A ridge or a valley that follows the line.
try width: 600
try height: 300
try shape: v
<!-- /guide-page -->

## path.path_offset
<!-- guide-page -->
how: The node makes a copy of each line. It moves each point of the copy to the side, at a right angle to the line. At a corner the point moves a little farther, so that the straight parts keep their distance.
effect distance: A higher value puts the new line farther away. A positive value moves it to the left of the drawing direction. A negative value moves it to the right. With Both sides the sign changes nothing that you see.
effect sides: One side gives one new line. Both sides gives two lines, one on each side. The first line is not in the result.
effect scale_by_width: On moves wide points farther than narrow points, so the two lines are not parallel. It changes nothing when all points have the width 1.
port path: The line to copy.
port path: Only the new lines.
when: Use it for the banks of a river, the edges of a road or a second ring around an area.
not: Do not use a large distance on a line with tight bends. The new line then crosses itself. For a soft area around a line, use Distance Field.
similar path.distance_field: Selects the ground near a line. It makes no new line.
look: One new line on each side of the valley, always at about the same distance.
try distance: 200
<!-- /guide-page -->

## path.distance_field
<!-- guide-page -->
how: The node measures the distance from each point of the ground to the nearest line. Distances above Max distance all get the same value.
effect max_distance: A higher value makes the bright band of Falloff wider. In Distance, more of the map gets its real distance. It also takes more time.
effect signed: Only for closed lines. On gives values below 0 inside the area. Falloff does not change.
port path: The lines to measure from.
port distance: The distance to the nearest line, in metres.
port falloff: White on the line and black at Max distance, with a soft change between.
when: Use Falloff to put sand, trees or color near a river or a road. Use Distance when a node needs the metres.
not: Do not use it to select the inside of an area. Region Mask does that. It needs a drawn line. It cannot measure from a shore in the ground.
similar path.region_mask: Selects the full inside of a closed line.
similar basic.mask_morphology: Makes a mask wider that you already have.
look: A soft white band follows each line.
try max_distance: 1500
<!-- /guide-page -->

## path.flatten_area
<!-- guide-page -->
how: The node makes all ground inside the closed line level. Around the area it makes a bank, so that the level ground meets the hills. Farther away the ground does not change.
effect level_from: Boundary mean uses the average height of the ground along the line, so you need little cut and fill. Absolute uses the value of Level. Per knot uses the heights of the points, so the area can slope.
effect level: Only when Level from is Absolute, or when it is Per knot and no point has a height. A higher value lifts the area. A level far above or below the ground makes high banks.
effect offset: Moves the level up or down. A value below 0 makes a basin, for example for a lake. A value above 0 makes a raised platform.
effect feather: A higher value makes a wide, soft foot around the area, so the flat ground looks larger. The Mask output also gets a wider soft edge. With 0 the bank starts at the line.
effect bank: A low value makes a wide, gentle bank. A high value makes a narrow, steep bank. 90 makes no bank, so a wall can stay at the edge.
effect reach: Only when the bank is long: a gentle Bank slope or a high step. A low value stops the bank early and leaves a steep end. Above the length of the bank it changes nothing.
port height: The ground that gets the flat area.
port area: The closed line around the area. An open line does nothing.
port fx.mask: The ground becomes flat only where the mask is white. Black areas keep their shape.
port height: The ground with the flat area.
port mask: White inside the area, with a soft edge as wide as Feather. The mask at Mask does not cut this output.
when: Use it for a town, a field, an airfield or the bed of a lake.
not: Do not use it for a road. Route Grade does that. Do not use it for terraces on all slopes. Step Terraces does that.
similar route.route_grade: Makes the ground level along a road.
similar surface.step_terraces: Makes many flat steps on all slopes.
look: One level area in the hills, with a smooth bank around it.
try offset: -50
try bank: 10
<!-- /guide-page -->

## path.region_mask
<!-- guide-page -->
how: The node finds the ground inside each closed line and makes it white. All other ground is black. Where two areas cover each other, the common part is black.
effect feather: A higher value makes a wide soft edge. The soft edge lies inside the line, so the full white area becomes smaller. 0 gives a sharp edge.
effect grow: A higher value moves the edge outward and makes the area larger. A value below 0 makes it smaller.
effect invert: On changes white and black. The mask then selects the outside.
port path: The closed lines. The node ignores open lines.
port mask: White inside the lines.
when: Use it to put forest, rock or color in an area with an exact edge. Connect it to a Mask input.
not: Do not use it for a soft, free area. Paint Mask is easier. Do not use it for areas that depend on height or slope. Band Select does that.
similar paint.paint_mask: You paint the area by hand.
similar basic.band_select: Selects ground by height or slope.
similar path.distance_field: Selects the ground near the line, not inside it.
look: One white area with the shape of the drawn line.
try feather: 400
try invert: true
<!-- /guide-page -->

# 6. Add rock and small shapes

## surface.rock_layers
<!-- guide-page -->
how: The node puts layers of hard and soft rock through the ground. Where a hard layer comes out, it makes a steep step. Between the steps the ground becomes almost flat. Then the node puts the average height back.
effect thickness: A higher value makes few, high steps. A lower value makes many small steps. Layers thinner than a few pixels show almost nothing.
effect variation: With 0 all layers have the same thickness. A higher value mixes thin and thick layers, so the steps are not regular.
effect hard_ratio: A higher value makes more steep steps and flatter ground between them. With 0 there are only soft waves on the slope.
effect riser: A higher value makes steeper steps and flatter benches. 0 removes the steps fully.
effect tilt: 0 keeps the steps level around a hill. A high value makes long, almost parallel steps that also cross flat ground.
effect dip_direction: Only when Tilt is more than 0. Turns the direction in which the layers go down.
effect fold_amount: A higher value bends the layers up and down, so a step climbs and falls along a slope. 0 keeps them straight.
effect fold_scale: Only when Fold amount is more than 0. A low value gives many small bends. A high value gives a few wide ones.
effect distortion: A higher value makes the step edges uneven and rough. With 0 the edges are clean.
effect seed: Gives other layers. The steps come at other heights.
effect per_block: On breaks the ground into blocks with straight edges. The steps do not meet at the edges, as at a fault.
effect block_size: Only when Per block is on. A lower value makes more and smaller blocks.
effect block_offset: Only when Per block is on. A higher value moves the layers of each block farther up or down. The steps then meet less well at the edges.
effect block_tilt: Only when Per block is on. A higher value gives each block its own direction of steps.
effect strength: 0 leaves the ground as it is. 0.3 gives weak steps. Above 1 the steps are higher than normal.
effect keep_scale: With thin layers you see almost no change. With thick layers a low value makes the steps lower and keeps the ground nearer to its old height.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the layers. On flat ground you see little.
port mask: The steps show only where the mask is white.
port height: The ground with steps.
port layer_id: The number of the layer at each place. Use it to give each layer its own color.
port riser: White on the steep steps of the hard layers. The Mask input does not cut this output.
port hardness: Bright on hard layers and dark on soft layers. Connect it to Hardness of an erosion node. The Mask input does not cut this output.
when: Use it for canyons, table mountains and cliffs with benches. Put it before Hydraulic Erosion, and use its Hardness there.
not: Do not use it for regular steps, such as rice fields. Step Terraces does that. Do not use it last, after erosion, when you want soft slopes.
similar surface.step_terraces: Makes equal steps. It has no hard and soft layers.
similar surface.surface_style: Makes layers, joints and soft material in one node.
similar compose.cliff_boost: Makes slopes steeper, but adds no layers.
look: Steps run around the hills, with flat benches between them.
try thickness: 150
try tilt: 15
try per_block: true
<!-- /guide-page -->

## surface.rock_joints
<!-- guide-page -->
how: The node draws two or three directions of cracks on the ground. The cracks cut the rock into blocks. Then each block moves a little up or down and tilts. The average height stays the same.
effect sets: 2 gives blocks with four sides. 3 adds a third direction of cracks, so the blocks are smaller and more pointed.
effect direction: Turns the full pattern of cracks.
effect set_angle: 90 gives almost square blocks. A low value gives long, narrow, slanted blocks.
effect spacing: A higher value makes larger blocks and fewer cracks. A low value makes a fine, rough surface.
effect stretch: A higher value makes long, straight cracks and larger height differences. 1 makes small blocks with short sides.
effect jitter: 0 gives a regular pattern. A higher value makes the blocks less equal.
effect crack_width: Only when Crack depth is more than 0. A higher value makes wide, soft cracks. When they are too wide, they run together. With 0 there are no cracks, only blocks.
effect crack_depth: Only when Crack width is more than 0. A higher value makes deep, dark cracks and a much rougher surface. 0 removes the cracks.
effect block_offset: A higher value makes large steps between the blocks. With 0 the blocks have the same level, but can still tilt.
effect block_tilt: A higher value turns the blocks to all sides, so the ground looks broken. With 0 they follow the slope.
effect seed: Gives another pattern of cracks. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak cracks. Above 1 the cracks are deeper and the steps are higher than normal.
effect keep_scale: With small blocks you see almost no change. With large, uneven blocks a low value makes their height differences smaller.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the cracks.
port mask: The cracks and blocks show only where the mask is white.
port height: The ground with blocks and cracks.
port cracks: White on the cracks. Use it to color them dark. The Mask input does not cut this output.
port block_id: One gray value for each block. Use it to give the blocks different colors.
when: Use it for bare rock, cliffs and rock floors that you see from near. Use a slope mask, so that only steep rock breaks.
not: Do not use it on soft hills, sand or grass. Do not use it when a pixel is larger than the blocks. You then see nothing or only noise.
similar surface.rock_layers: Cuts along level layers, not along standing cracks.
similar surface.surface_style: Has ready styles with joints.
look: Go closer. Lines cut the rock into blocks of different heights.
try block_tilt: 10
try sets: 3
<!-- /guide-page -->

## rock.rock_masses
<!-- guide-page -->
how: The node divides the map into squares. In some squares it puts one large rock with flat sides. The rock stands partly in the ground and leans with the slope. The node only adds rock. It never cuts the ground.
effect spacing: A higher value makes fewer, larger rocks. A low value makes many small rocks.
effect density: A higher value fills more squares with a rock. With 1 each square has a rock. With 0 there are none.
effect size: A higher value makes wider rocks that touch and cover more ground. They also become taller.
effect height: A higher value makes taller rocks up to a limit. Small rocks cannot become very tall. After the limit they become narrow and pointed, and then smaller again. Increase Size too, or Wall angle.
effect height_variation: With 0 all rocks have the same height. With 1 some rocks are tall and others almost disappear.
effect facets: 4 gives rough blocks with long corners. 12 gives almost round rocks.
effect wall_angle: A low value makes low rocks with gentle sides. A high value makes steep walls and taller rocks.
effect top_tilt: A higher value makes slanted tops. 0 gives tops without a tilt of their own.
effect follow_slope: You see it only on steep ground. With 1 the rocks lie along the slope. With 0 they stand level and stick out far on the low side.
effect sink: 0 puts the full rock on the ground. A higher value puts it deeper. With 1 almost nothing stays above the ground.
effect blend: A higher value makes a soft foot and joins rocks that touch. 0 gives a sharp edge to the ground.
effect roughness: A higher value adds small bumps to the rock. The change is small. The ground between the rocks stays clean.
effect seed: Puts the rocks at other places and gives them other shapes. A higher value is not better.
port height: The ground that the rocks stand on.
port mask: Rocks come only where the mask is white. In gray areas there are fewer rocks.
port height: The ground with the rocks.
port rock: White on the rocks, with a soft edge. Use it to give the rock its own color.
when: Use it for large rocks and rock towers that are part of the ground. Use a mask to keep them away from rivers and towns.
not: Do not use it for thousands of small stones. Rock Scatter does that. Do not use it for one mountain. Landform does that.
similar life.rock_scatter: Puts many loose stones on the ground.
similar surface.rock_joints: Breaks the ground itself into blocks.
look: Large rocks with flat sides stand on the ground.
try density: 1
try size: 0.7
try facets: 4
<!-- /guide-page -->

## form3d.volume_displace
<!-- guide-page -->
how: The node moves each point of the ground along the direction that the ground faces. Flat ground moves up and down. A steep wall moves to the side. A noise or a pattern decides how far. Then the node keeps only the top surface.
effect source: 3D noise gives irregular bumps. Pattern gives a regular surface, such as cells or bricks, and stronger relief.
effect amplitude: A higher value makes larger bumps and hollows. A very high value makes a wild, torn wall. 0 changes nothing.
effect scale: Only when Source is 3D noise. A low value gives many small bumps. A high value gives a few wide bends, and the wall stays almost smooth.
effect octaves: Only when Source is 3D noise. 1 gives soft, round bumps. More layers add small detail and make the large bumps a little weaker. Above 3 you see little change.
effect roughness: Only when Source is 3D noise, with more than one octave. A low value gives smooth, large bumps. A high value gives many small, sharp ones.
effect pattern: Only when Source is Pattern. Changes the shape on the surface: bricks, planks, rings, cells, six-sided cells, stripes, round studs or a woven surface.
effect pattern_size: Only when Source is Pattern. A higher value makes all parts of the pattern larger. When the parts are too small for the pixels, you see only noise.
effect count: Only when Source is Pattern. A higher value puts more and smaller parts in each tile. 1 gives one large part for each tile.
effect smoothing: You see little change up to 40 m. A very high value removes most of the bumps on a wall.
effect steep_only: 1 changes only steep slopes, and flat ground stays clean. 0 puts the same bumps on all ground.
effect seed: Gives other bumps. With a pattern the change is clear for cells and planks, and small for the other patterns.
port height: The ground with the walls to change.
port fx.mask: The surface moves only where the mask is white. Black areas keep their shape.
port height: The ground with bumps on the walls.
port overhang: White where the moved wall hangs over the ground below it. It is often fully black. White comes with a high Amplitude or with a pattern.
when: Use it after a Landform with a steep wall, when the wall looks too smooth. Set Steep only to 1.
not: Do not use it to make caves. The ground keeps only one height at each place. For small bumps on all ground, use Fine Detail.
similar surface.fine_detail: Adds small bumps that go only up and down.
similar surface.rock_joints: Breaks the rock into blocks with cracks.
look: The steep walls have bumps and hollows. The flat ground is the same as before.
try amplitude: 80
try source: pattern
try steep_only: 0
<!-- /guide-page -->

## rock.gully_carve
<!-- guide-page -->
how: The node finds the direction in which each slope goes down. It then cuts narrow gullies in that direction. Flat ground gets no gullies. The node puts the cut material back near the cut, so the average height stays the same.
effect depth: A higher value makes deeper gullies with steeper sides.
effect spacing: A higher value makes fewer gullies that lie farther apart. A low value makes many small ones.
effect stretch: A higher value makes long, straight gullies that run down the slope. A low value makes short, curled marks that do not look like gullies.
effect width: A low value makes thin lines. A high value makes broad, soft valleys that are less deep.
effect sharpness: A low value makes wide, round gullies. A high value makes narrow cuts, and more of the slope stays as it was.
effect rills: A higher value adds small gullies between the large ones. You see the finest sets only at a high resolution.
effect meander: A higher value makes the gullies bend. With 0 they are almost straight.
effect min_slope: A higher value keeps the gullies on steep ground only. When all slopes are more gentle than this, nothing changes. With 0 gullies start almost at the top.
effect slope_feather: A low value starts the gullies with full depth at Min slope, with a hard edge. A high value makes them weak on slopes that are not steep.
effect flow_scale: A higher value makes the gullies follow the large slope only. On a small hill it also makes them weak, and a very high value removes them.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak gullies. Above 1 the gullies are deeper than Depth.
effect keep_scale: You see almost no change. A low value puts the material back closer to the gully.
port height: The ground with the slopes to cut.
port mask: Gullies come only where the mask is white.
port height: The ground with gullies.
port gullies: Bright in the gullies. Use it to color them.
when: Use it on bare slopes, loose hills and the sides of a volcano. It is faster than a full erosion.
not: Do not use it for real rivers and valleys that join. Hydraulic Erosion does that. Do not use it on flat land.
similar rock.branching_gullies: Cuts gullies with side branches.
similar erosion.rill_lines: Water cuts thin lines down the slopes.
similar erosion.hydraulic_erosion: Lets water cut valleys. It takes more time.
look: Narrow gullies run straight down the slopes. The flat ground has none.
try depth: 30
try width: 0.5
try min_slope: 20
<!-- /guide-page -->

## rock.branching_gullies
<!-- guide-page -->
how: The node cuts large gullies down the slopes. Then it cuts smaller ones into the sides of the large ones, and again smaller ones into those. In this way the gullies get branches. Flat ground gets no gullies.
effect depth: A higher value makes deep valleys with sharp ridges between them. It also lifts the ridges, not only cuts the valleys.
effect spacing: A higher value makes fewer, wider gullies. A low value makes many narrow ones close together.
effect octaves: 1 gives only large, smooth gullies without branches. More sets add small branches. Above 4 you see little change.
effect roughness: 0 gives only the large gullies. A higher value makes the small branches deeper and the slopes much rougher.
effect stretch: A higher value makes long, straight gullies. A low value makes them bend or end sooner.
effect sharpness: 1 gives valleys and ridges with the same shape. A higher value gives narrow valleys with broad ridges, and changes less of the ground.
effect min_slope: A higher value keeps the gullies on steep ground only. When all slopes are more gentle than this, nothing changes.
effect slope_feather: A low value starts the gullies with full depth at Min slope, with a hard edge. A high value makes them weak on slopes that are not steep.
effect flow_scale: A higher value makes the gullies follow the large slope only. On a small hill it also makes them weak, and a very high value removes them.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
port height: The ground with the slopes to cut.
port mask: Gullies come only where the mask is white.
port height: The ground with branching gullies.
port gullies: White in the deep part of the gullies. Use it to color them.
when: Use it on mountains when you want a fast, eroded look. Use it when Hydraulic Erosion takes too much time.
not: Do not use it when the rivers must be correct. The gullies do not always join, and some end on the slope. Hydraulic Erosion is better for that.
similar rock.gully_carve: Cuts one set of gullies and keeps the average height.
similar erosion.hydraulic_erosion: Makes real valleys with water. It takes more time.
look: Large gullies run down the slopes, with small side gullies in their walls.
try depth: 60
try octaves: 1
try spacing: 600
<!-- /guide-page -->

## surface.deposit_smooth
<!-- guide-page -->
how: The node lets material move from bumps into hollows, as loose earth does. It does this only on gentle ground. Steep ground keeps its shape. No material is lost.
effect radius: A higher value removes larger bumps and fills larger hollows. A very high value also makes steep ground lower and more gentle.
effect slope_limit: A higher value also makes steeper ground smooth. A low value keeps more of the ground rough.
effect strength: 0 leaves the ground as it is. 0.3 gives a weak effect. Above 1 it goes too far and makes new, reversed bumps.
effect keep_scale: You see little change. A low value moves less material and keeps the large hills nearer to their old height.
effect slope_range: Only ground with a slope in this range changes. The node reads the slope of each small bump, so the edge of the area is uneven.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that you want to make smooth.
port mask: The ground becomes smooth only where the mask is white.
port height: The ground with smooth, gentle parts and rough, steep parts.
when: Use it after rock nodes or erosion, to get smooth valley floors. Use it where soil or sand must lie.
not: Do not use it to make all ground soft. Blur does that. Do not use a very large radius when the high rock must stay.
similar basic.blur: Makes all ground smooth, also the cliffs.
similar erosion.debris_settle: Lets loose material roll down and stop at the foot of a slope.
look: The gentle ground is clean. The steep rock still has its detail.
try radius: 300
try slope_limit: 50
<!-- /guide-page -->

## surface.fine_detail
<!-- guide-page -->
how: The node adds small waves to the ground. It starts with the size in Scale and adds smaller ones down to the size of a pixel. Steep ground can get more of them. The average height stays the same.
effect kind: Smooth gives round, weak bumps. Ridged gives small sharp crests, and the ground looks rougher.
effect scale: A higher value makes wider bumps. A low value makes the ground rough and grainy. When Scale is smaller than two pixels, you see no detail.
effect amplitude: A higher value makes higher bumps. They reach only about half of this value above and below the ground, and less on flat ground.
effect roughness: A higher value makes the small bumps stronger and the large ones weaker. With a low value you see mostly bumps of one size.
effect slope_scale: 0 puts the same detail on all ground. With 1 flat ground stays almost smooth, and only slopes get detail.
effect seed: Gives other bumps of the same kind. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak bumps. Above 1 the bumps are higher than normal.
effect keep_scale: You see almost no change, because the bumps are small.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the detail.
port mask: Detail comes only where the mask is white.
port height: The ground with small bumps.
when: Use it as one of the last height nodes, for ground that you see from near. Use a high build resolution, so that the small bumps show.
not: Do not use it to make hills. Noise does that. Do not put it before the erosion nodes. Put it after them.
similar basic.noise: Makes the large hills, and can also be a detail layer.
similar surface.surface_style: Adds a full rock surface, not only bumps.
look: Go closer. The ground has small bumps. From far away you see almost no change.
try scale: 200
try amplitude: 12
try slope_scale: 0
<!-- /guide-page -->

## surface.step_terraces
<!-- guide-page -->
how: The node divides the height into equal steps. It makes the ground flat at each step and steep between two steps. A noise moves the edges a little, so that they look natural. The average height stays the same.
effect step: A higher value makes few, high steps with broad flat parts. A low value makes many small ones. Steps closer than a few pixels disappear.
effect sharpness: 0 leaves the slope as it is. A higher value makes flatter steps with steeper sides. Above 0.7 the change is small.
effect offset: Moves all steps up or down, so the edges lie at other places. A move of one full Step height gives the same result as 0.
effect level_noise: With 0 the edges follow one height exactly. A higher value makes them go up and down along the slope.
effect noise_scale: Only when Level noise is more than 0. A low value makes short, rough waves in the edges. A high value makes long, calm bends.
effect seed: Only when Level noise is more than 0. Gives other bends in the edges. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak steps. Above 1 the flat parts start to slope the wrong way.
effect keep_scale: With small steps you see almost no change. With high steps a low value keeps the ground nearer to its old height.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the steps.
port mask: Steps come only where the mask is white.
port height: The ground with flat steps.
when: Use it for rice fields, open mines and stepped hills. Use a mask to put the steps on one slope only.
not: Do not use it for natural rock with hard and soft layers. Rock Layers does that. Do not use it for one flat place. Flatten Area does that.
similar surface.rock_layers: Makes uneven steps with tilt and folds.
similar path.flatten_area: Makes one area flat, inside a line.
look: The slopes are now stairs with flat steps.
try step: 200
try level_noise: 40
<!-- /guide-page -->

## surface.surface_style
<!-- guide-page -->
how: The node runs a short chain of surface nodes with ready values. Style decides which nodes it uses, such as Rock Layers, Rock Joints and Deposit Smooth. The Expand button puts these nodes in the graph.
effect style: Changes the kind of rock. Layered rock gives steps. Jointed rock gives blocks and cracks. Weathered gives small, worn blocks. Sediment-soft gives low, soft steps. Alpine gives large, tilted blocks and is the roughest. Desert rock gives steps with cracks.
effect scale: A higher value makes larger layers and blocks, and a stronger change. A low value makes many small ones.
effect age: A higher value makes softer steps and blocks in Layered rock, Weathered and Sediment-soft. In Desert rock the cracks disappear, but the high steps stay. It changes nothing in Jointed rock, and almost nothing in Alpine.
effect seed: Gives other layers and cracks. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives a weak rock surface. Above 1 the steps and blocks are stronger than normal.
effect keep_scale: You see little change. A low value keeps the ground nearer to its old height, so the steps are a little lower.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the rock surface.
port mask: The rock surface shows only where the mask is white.
port height: The ground with the rock surface.
when: Use it when you want rock quickly and do not want to set many values. Put it after the large shapes and before Hydraulic Erosion.
not: Do not use it when you need the Hardness, Riser or Cracks mask. Use Rock Layers or Rock Joints for that. Do not put it after Rock Layers. The two sets of steps then mix.
similar surface.rock_layers: Only the layers, with more settings.
similar surface.rock_joints: Only the blocks and cracks, with more settings.
similar surface.step_terraces: Only regular steps.
look: The full ground has a rock surface: steps, blocks or cracks.
try style: alpine
try scale: 80
try age: 1
<!-- /guide-page -->

# 7. Erosion

## erosion.thermal_erosion
<!-- guide-page -->
how: Rock that is steeper than the Talus angle breaks into loose rock. The loose rock slides down and stops where the slope is gentle enough. The node repeats this many times. No rock is lost, except where the Removal mask is white.
effect iterations: More steps move the rock further down, so more slopes reach the Talus angle. The first steps change the ground most. More steps take more time.
effect talus: A lower value makes the slopes gentler and the ground smoother. A higher value lets less rock slide, so the steep slopes stay.
effect talus_detail: Only when the view or the build is finer than Simulation resolution. More steps also make the small steep places stable. 0 leaves the small steep places as they are.
effect mode: Talus breaks the rock in small parts. Collapse breaks all of the too steep rock at once. You see a difference only with few Iterations or a low Weathering.
effect erode_bedrock: On breaks the steep rock. Off keeps the rock and moves only the loose rock of the Debris input. Off without a wire on Debris changes nothing.
effect weathering: Only when Mode is Talus. A lower value breaks less rock in the same number of steps. 0 breaks no rock. Values above 0.5 change almost nothing.
effect rate: A higher value moves the loose rock faster, so the slopes become stable in fewer steps. A low value leaves more steep ground.
effect anisotropy: A higher value moves more rock toward the Direction and less rock the other way. It also moves less rock in total. 0 treats all directions the same.
effect direction: Only when Anisotropy is more than 0. It sets the side to which more rock falls. 0 is north and 90 is east.
effect removal_rate: Only when Removal has a wire. A higher value takes the loose rock away faster. Even a low value lowers the ground much after many steps.
effect mask_depth: A lower value makes the Wear and Soil flow masks whiter. It does not change the ground.
effect sim_res: A higher value takes more time and moves less rock in the same number of steps. A lower value is faster and changes larger shapes. 0 uses the setting of the build.
port height: The ground whose steep slopes break.
port debris: The depth of the loose rock at the start, in metres. It is a part of the ground, so the ground does not become higher. Without a wire there is none.
port area: Rock breaks and slides only where the mask is white. Rock from a white area can still come down on black ground.
port removal: White takes the loose rock away. The ground then becomes lower. Flow of Hydraulic Erosion is a good mask for it.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with stable slopes.
port debris: The depth of the loose rock at the end, in metres.
port wear: White where the rock broke.
port soil_flow: White where much loose rock moved.
port masks: The mask set with the loose rock as a mask and as a depth.
when: Use it after Hydraulic Erosion or Cut Deepen, to make the valley sides stable. Use it to put loose rock at the foot of steep slopes.
not: Do not use it when you want to keep high cliffs. Do not use it to cut valleys, because it has no water.
similar erosion.talus_apron: Breaks only the rock above a second angle, the Cliff angle. The slopes below that angle do not change.
similar erosion.debris_settle: Moves only the loose material, and water moves it. The rock does not break.
similar surface.deposit_smooth: Makes the gentle ground smooth. It does not move rock down.
look: The steep slopes are now smooth and even, and loose rock fills the ground below them.
try talus: 25
try iterations: 300
try weathering: 0.05
<!-- /guide-page -->

## erosion.hydraulic_erosion
<!-- guide-page -->
how: The node finds the way that water takes down the ground. More water and a steeper slope cut deeper. The water carries the material and drops it where it becomes slow. Each step starts from the new ground.
effect iterations: More steps cut deeper valleys and fill more hollows. More steps take more time.
effect erosion: A higher value cuts deeper in each step. 3 at 24 steps gives almost the same depth as 80 steps at 1.
effect deposition: A higher value leaves more material on the map, so the valleys are less deep. 0 takes almost all material away, and the hollows stay open.
effect talus: A lower value lets the valley sides slide, so the slopes become gentler and smoother. A higher value keeps steep valley sides.
effect channel_area: Only when the view or the build is finer than Simulation resolution. A lower value starts the channels nearer to the tops. The change is small.
effect incision: Only when the view or the build is finer than Simulation resolution. A higher value cuts the ground deeper and makes it smoother. 0 adds no fine cuts.
effect droplets: Only when the view or the build is finer than Simulation resolution. A higher value adds more small water lines. 0 adds none.
effect droplet_flow: Only when Droplets is more than 0, and the view or the build is finer than Simulation resolution. Independent makes many small lines. Discharge and momentum joins them into wider rivers and takes much more time.
effect river_rounds: Only when Droplet flow is Discharge and momentum. More rounds make the joined rivers clearer. More rounds also take more time.
effect routing: Random per iteration makes the rivers less straight. The valleys are a little less deep. The main rivers stay.
effect preserve_volume: On makes the filled material equal to the cut material, so the low ground becomes higher. On an island most material goes into the sea. On then makes very high peaks.
effect creep: A higher value makes the hills rounder and the slopes gentler. The small shapes disappear. 0 is off.
effect critical_slope: Only when Creep is more than 0. A lower value moves the soil faster on steep ground, so the slopes become gentler. A higher value keeps more of the steep shapes.
effect bedrock_mode: None lets the water cut to any depth. Input uses the Bedrock input as the lowest level. From elevation and slope lets the water cut only the soil, so the cliffs stay.
effect soil_depth: Only when Bedrock is From elevation and slope. A higher value lets the water cut deeper before it stops.
effect soil_rise: Only when Bedrock is From elevation and slope. A higher value gives more soil on high ground, so the high valleys become deeper.
effect cliff_angle: Only when Bedrock is From elevation and slope. A lower value protects more of the slopes. A higher value lets the water cut steeper ground too.
effect uplift_rate: Only when Uplift has a wire. A higher value lifts the land more where the mask is white. The land can become much higher than the first ground.
effect duration: Only when Uplift has a wire. A longer time lifts the land more. 3 times the time gives the same result as 3 times the rate.
effect mask_depth: A lower value makes the Wear, Deposit and Soil flow masks whiter. It does not change the ground.
effect seed: Gives other small valleys. The main rivers stay almost the same.
effect sim_res: A lower value is faster and cuts deeper, wider valleys. A higher value is slower and makes narrower valleys. Set it before the other settings, because it changes the depth. 0 uses the setting of the build.
port height: The ground before the rain.
port hardness: White ground is hard rock. The water cuts it much more slowly. Black ground is normal rock.
port rain: White ground gets full rain and black ground gets none. Water from other places can still cut the black ground. Climate can give this mask.
port area: The water cuts only where the mask is white. Slopes steeper than the Talus angle can still slide in the black area.
port loose: The depth of loose material, in metres. Water cuts it faster than rock, so the valleys become deeper.
port bedrock: The level that the water cannot cut. It works only when Bedrock is Input.
port outlets: White points let water and material leave the map. The water does not cut the white points. Use it for a hollow, so that less material stays in it.
port uplift: White ground rises during the erosion. The rise is Uplift rate multiplied by Duration, and the default is 1,000 m.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with valleys and filled hollows.
port flow: White where much water flows. Use it for the colors and the plants.
port flow_dir: The direction of the water at each point.
port wear: White where the water cut the ground.
port deposit: White where the material came down.
port sediment: White where the water carries much material. It is not a map of the filled hollows. Deposit gives that map.
port soil_flow: White where the loose ground slid down the slopes.
port masks: The mask set with Wear, Deposit and Flow.
when: Use it after the large shapes and before the small rock detail. Use it for all ground with valleys and rivers. Use its Flow output for the colors and the plants.
not: Do not use it for dry sand dunes. Do not use it to cut one river in an exact place, because River Channel does that. Do not use Preserve volume on an island.
similar erosion.cut_deepen: Cuts valleys and drops no material. Use it for canyons.
similar erosion.thermal_erosion: Moves loose rock without water. Many mountains need both nodes.
similar rock.gully_carve: Cuts gullies on the slopes and puts the material down near them. It makes no river network.
look: New valleys go down from the high ground, and the hollows have a flat floor.
try iterations: 80
try erosion: 3
try deposition: 0
<!-- /guide-page -->

## erosion.cut_deepen
<!-- guide-page -->
how: The node finds the way that water takes down the ground. The water cuts the ground and takes all material away. Walls that are steeper than the Wall angle fall down.
effect iterations: More steps make deeper valleys. More steps take more time.
effect erosion: A higher value cuts deeper in each step. More Iterations give a similar result.
effect wall_angle: A lower value makes wide valleys with gentle sides. A higher value keeps steep, narrow walls. Above 55 degrees the change is small on most ground.
effect channel_area: Only when the view or the build is finer than Simulation resolution. A lower value starts the channels nearer to the tops. The change is small.
effect incision: Only when the view or the build is finer than Simulation resolution. A higher value cuts the ground deeper and makes it smoother. 0 adds no fine cuts.
effect mask_depth: A lower value makes the Wear mask whiter. It does not change the ground or the Flow mask.
effect seed: Gives other small valleys. The depth stays almost the same.
effect sim_res: A lower value is faster and cuts deeper, wider valleys. A higher value is slower and makes narrower valleys. 0 uses the setting of the build.
port height: The ground that the water cuts.
port hardness: White ground is hard rock. The water cuts it much more slowly.
port rain: White ground gets full rain and black ground gets none. Water from other places can still cut the black ground.
port area: The water cuts only where the mask is white. Black ground keeps its shape.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with deep valleys.
port wear: White where the ground became lower.
port flow: White where much water flows.
port masks: The mask set with Wear and Flow.
when: Use it to make canyons and gorges. Use it after Hydraulic Erosion, to make some of the valleys deeper. Connect a mask to Area when you want this in one place only.
not: Do not use it to make flat valley floors, because it fills nothing. Do not use it to cut one river in an exact place, because River Channel does that.
similar erosion.hydraulic_erosion: Also drops the material in the low places.
similar rock.gully_carve: Cuts gullies on the slopes. You set their distance and depth.
similar water.river_channel: Makes one river with bends.
look: The valleys are deeper and sharper, and the ground between them stays high.
try iterations: 60
try erosion: 5
try wall_angle: 35
<!-- /guide-page -->

## erosion.talus_apron
<!-- guide-page -->
how: Rock that is steeper than the Cliff angle breaks into loose rock. The loose rock falls and makes piles below the cliff. The slope of the piles is near the Talus angle. The total quantity of rock stays the same.
effect iterations: More steps let more rock fall, so the piles become larger. The first steps change the ground most. More steps take more time.
effect cliff_angle: A lower value breaks more slopes and makes larger piles. A higher value breaks only the steepest cliffs. Nothing changes when no slope is steeper than this value.
effect talus: A lower value makes flatter piles that go further from the cliff. A higher value makes short, steep piles. When it is above the Cliff angle, it also replaces the Cliff angle.
effect talus_detail: Only when the view or the build is finer than Simulation resolution. More steps make the cliffs and the piles smoother. 0 leaves the small steep places as they are.
effect weathering: A lower value breaks less rock in the same number of steps. 0 breaks no rock. Values above 0.5 change almost nothing.
effect mask_depth: A lower value makes the debris mask in the Masks output whiter. It does not change the ground or the Debris output.
effect sim_res: A higher value takes more time and moves less rock in the same number of steps. A lower value is faster and makes larger piles. 0 uses the setting of the build.
port height: The ground with cliffs.
port area: The rock breaks only where the mask is white. The loose rock can still fall on black ground.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The cliffs with loose rock below them.
port debris: The depth of the loose rock, in metres. Connect it to Loose of Debris Settle.
port masks: The mask set with the loose rock as a mask and as a depth.
when: Use it after a node that makes cliffs, such as Cliff Boost, Rock Layers or Cut Deepen. Use it when the slopes that are not cliffs must keep their shape.
not: Do not use it on soft hills, because no slope is steep enough. Do not use it to make all slopes stable, because Thermal Erosion does that.
similar erosion.thermal_erosion: Breaks all rock above the Talus angle. The full mountain becomes gentler.
similar erosion.debris_settle: Moves loose material that is already there. It makes no new loose rock.
look: An even slope of loose rock goes down from each cliff, and the cliff is less high.
try cliff_angle: 45
try talus: 20
try iterations: 500
<!-- /guide-page -->

## erosion.debris_settle
<!-- guide-page -->
how: Many small drops of water run down the ground. Each drop takes loose material and leaves it where the drop becomes slow. The rock below the loose material does not change. The node works on small shapes, so its result depends on the size of the pixels.
effect depth: Only when Loose has no wire. A higher value gives the water more material to move, so the hollows fill more. Above some depth nothing more changes, because the water cannot carry more. 0 changes nothing.
effect spacing: A lower value starts more drops, so more material moves. The node then takes more time. A higher value moves less material.
effect steps: More steps let each drop run further, so the material goes further down. The distance is in pixels, so a finer view gives shorter paths.
effect rounds: More rounds move more material and fill the hollows more. More rounds take more time.
effect pickup: A higher value lets each drop take more material, so the hollows fill more. 0 moves nothing. Values above 0.3 change less.
effect drop: A higher value leaves the material earlier, so the thickest piles become less thick. The change is small.
effect inertia: 0 follows each small bump and puts the material in a few thick piles. A higher value makes the drops run straight and spreads the material more.
effect seed: Starts the drops at other points. The small piles change, but the quantity of moved material stays almost the same.
port height: The ground with the loose material on it.
port loose: The depth of the loose material, in metres. It replaces Loose depth. Connect Debris of Talus Apron or Thermal Erosion.
port height: The ground after the water moved the loose material.
port debris: The depth of the loose material at the end, in metres.
port soil_flow: White where many drops ran. It is also white where there was no loose material.
when: Use it after Thermal Erosion or Talus Apron, to move the loose rock into the hollows. Use it when the rock must keep its shape.
not: Do not use it to cut valleys, because Hydraulic Erosion does that. Do not use it when one pixel is larger than 64 m, because it then changes nothing.
similar erosion.hydraulic_erosion: Also cuts the rock and makes valleys.
similar erosion.rill_lines: Also uses drops of water, but it cuts the ground and drops nothing.
similar surface.deposit_smooth: Makes the gentle ground smooth without water. It is much faster.
look: The small hollows and valley floors are fuller, and the slopes above them lose some loose rock.
try spacing: 1.5
try rounds: 3
try pickup: 0.05
<!-- /guide-page -->

## erosion.rill_lines
<!-- guide-page -->
how: Many small drops of water run down the ground. Each drop cuts a thin line. The node drops no material, so the ground can only become lower. The lines are some pixels wide, so a finer view gives thinner and less deep lines.
effect strength: A higher value cuts deeper. 0 cuts nothing. On gentle ground, values above 1 change almost nothing. On steep ground, higher values still cut deeper.
effect spacing: A lower value starts more drops, so more lines cut the ground and the ground becomes lower. A higher value gives a few separate lines. A low value takes more time.
effect steps: More steps make longer lines and cut more ground. The length is in pixels, so a finer view gives shorter lines.
effect rounds: More rounds cut deeper and make the lines clearer. More rounds take more time.
effect inertia: 0 makes lines that follow each bump and join like branches. A higher value makes straighter lines that cover more ground.
effect seed: Starts the drops at other points, so the lines move. The mean depth stays almost the same.
port height: The ground that gets the lines.
port height: The ground with the thin water lines.
port mask: White where many drops ran. Use it for the color of the lines.
port flow_dir: The mean direction of the drops at each point.
when: Use it on smooth slopes, to add thin water lines. Use it after Hydraulic Erosion, as the last small detail.
not: Do not use it to make large valleys. Do not use it when one pixel is larger than 64 m, because it then changes nothing. Pixels of nearly 64 m make deep, wide cuts, not thin lines.
similar erosion.hydraulic_erosion: Makes large valleys. Its Droplets setting also adds small water lines.
similar rock.gully_carve: Makes larger gullies with a depth in metres.
similar rock.branching_gullies: Makes gullies with side branches.
look: The slopes have thin lines that go down, and the ground is a little lower.
try strength: 0.3
try spacing: 6
try rounds: 3
<!-- /guide-page -->

## datamaps.soil_cover
<!-- guide-page -->
how: The node makes a mask of the ground with soil. Without a soil map, it looks at the shape of the ground. Gentle ground and hollows become bright, and steep ground and crests become dark. A wire on Sediment or Soil Flow replaces this with the map from that wire.
effect max_slope: Only when Sediment and Soil Flow have no wire. A lower value removes the soil from more slopes. A higher value also puts soil on steep ground.
effect scale: Only when Sediment and Soil Flow have no wire. A higher value ignores small bumps and hollows. A very high value makes almost all ground the same gray. 0 shows each small shape.
effect base: Only when Sediment and Soil Flow have no wire. A higher value makes all ground that is not steep brighter.
effect concavity: Only when Sediment and Soil Flow have no wire. A higher value makes the hollows brighter and the crests darker. At 0 only the slope decides.
effect radius: Only when Sediment and Soil Flow have no wire. A higher value also counts the gentle hollows and crests, so the difference between them becomes stronger. A lower value makes it weaker.
effect flow_weight: Only when Flow has a wire, and Sediment and Soil Flow have none. A higher value makes the ground along the water brighter. 0 ignores the water.
effect full: Only when Flow, Sediment or Soil Flow has a wire. A lower value makes weak parts of that map brighter. It does not change ground where the map is black.
port height: The ground for the slope and the hollows. The node does not use its shape when Sediment or Soil Flow has a wire.
port flow: White where much water flows. The node adds soil there. It has no effect when Sediment or Soil Flow has a wire.
port sediment: White where the water carries much material. This map replaces the estimate. Steep ground can then also be white.
port soil_flow: White where loose ground moved. This map replaces the estimate. When Sediment also has a wire, the higher value counts.
port mask: White where much soil is, and black where there is none.
when: Use it for the color of soil and for the places of plants. Leave Sediment and Soil Flow open when you want to set the result with the slope and the hollows.
not: Do not use it to change the ground, because it only makes a mask. Do not use it to select one slope or one height band. Band Select is easier.
similar datamaps.slope: Shows only how steep the ground is.
similar datamaps.curvature: Shows only the hollows or the crests.
similar basic.band_select: Selects the ground between two slopes or two heights.
look: With a wire on Sediment, the mask is bright along the ways of the water. Without it, the hollows are bright and the steep sides are black.
try full: 0.2
<!-- /guide-page -->

# 8. Sea, lakes and rivers

## datamaps.coastal_fetch
<!-- guide-page -->
how: The node looks from each water point in many directions. It measures how far the open water goes until it meets land. The land beside the water takes the value of the nearest water point.
effect directions: You see almost no change. With 8 or 32 directions the distances in the test changed by less than 1 %.
effect max_fetch: The longest distance that counts. A low value makes more of the coast and the water white. Use a low value for a small world, for example 1,000 m.
effect use_wind: Off uses all directions, so the water is bright all around an island. On uses one wind direction. The coast that faces the wind becomes white and the other side becomes dark.
effect wind_from: Only when Wind Direction is on. Moves the white side of the island to the side where the wind comes from. 0 is north, 90 is east.
effect shore_band: How far the values go onto the land. 0 leaves all land black. A high value gives wide strips on the land.
port height: The ground with the coast. Ground below the sea level of the world is water.
port water: Shows where water is. Without a wire, the node uses the sea level of the world. A lake above the sea level counts only with this wire.
port fetch: The distance over open water, in metres. Land outside the Shore Band is 0.
port exposure: The same as a mask: white at open coasts, dark in bays.
when: Use it before Coastline Shaper, to make wide beaches on the open coast. Use it to put foam, sand or another color on the coast that gets large waves.
not: Do not use it on ground without a sea or a lake: all of the map is then black. It does not change the ground.
similar water.coastline_shaper: Makes the beach. It can read the Exposure of this node.
similar path.distance_field: Measures the distance to a line that you draw. It does not look at water or wind.
look: The coast with open water in front of it is bright. The bays are darker.
try use_wind: true
try max_fetch: 1000
<!-- /guide-page -->

## water.coastline_shaper
<!-- guide-page -->
how: The node finds the line where the water meets the land. Then it measures the distance of each point to this line. Shore profile uses this distance to make a sea bed, a beach and a step behind the beach.
effect mode: Shore profile makes a beach and a shallow sea bed. Smooth shore only makes the ground near the water softer. It makes no beach, and the change is small.
effect shore_slope: Only when Mode is Shore profile. A higher value makes the sea bed near the shore deeper and steeper. You see it below the water.
effect shoreface_width: Only when Mode is Shore profile. A higher value makes the shallow water much wider. The Beach mask goes farther into the sea.
effect shelf_slope: Only when Mode is Shore profile. The change is small. A higher value makes the sea bed behind the shallow water a few metres deeper.
effect shelf_width: Only when Mode is Shore profile. A higher value makes a wide, flat sea bed around the land. 0 makes the sea bed drop steeply behind the shallow water.
effect berm_width: Only when Mode is Shore profile. Width of the dry beach. A higher value makes a wider beach and cuts more of the land behind it. 0 leaves no dry beach.
effect berm_height: Only when Mode is Shore profile. A higher value makes the back of the beach higher, so the beach goes up more. 0 makes a flat beach.
effect scarp_height: Only when Mode is Shore profile. Height of the step behind the beach. A higher value makes a clearer step. You see it only near the beach.
effect scarp_width: Only when Mode is Shore profile. A low value makes a sharp step. A high value makes a gentle slope and cuts more of the land behind the beach.
effect smoothing_band: A higher value makes a softer change between the new coast and the old ground. It also makes the Shoreline mask wider. With 0 the Shoreline mask is empty.
effect exposure_widening: Only when Mode is Shore profile, and only with a wire at Exposure. A higher value makes the beach and the shallow water wider on open coast. 0 gives all coasts the same width.
port height: Ground with a coast.
port water: Shows where the water is. Without a wire, water is the ground below the sea level of the world.
port exposure: Makes the beach wider where the mask is white. Connect Exposure of Coastal Fetch.
port height: The ground with the new coast.
port shoreline: A thin, soft line at the edge of the water.
port beach: White on the dry beach. It becomes darker into the sea.
when: Use it after the erosion and before Water Bodies, when the land goes into the sea without a beach.
not: Do not use it for a lake above the sea level. The node always measures the beach from the sea level of the world. Do not use it for ground without a sea.
similar water.water_bodies: Puts water on the ground. It does not make a beach.
similar path.flatten_area: Makes flat ground in an area that you draw.
look: The land has a light beach, and the sea near it is shallow and smooth.
try shoreface_width: 1000
try shelf_width: 3000
try mode: smooth
<!-- /guide-page -->

## water.river_channel
<!-- guide-page -->
how: The node first makes a start line. This is your Guide, or the main valley of the ground. Then it lets the bends of the line grow in many small steps. Last, it cuts the bed, the banks and the flat ground beside the river.
effect seed: Gives other bends in the same valley. A higher value is not better.
effect width: A higher value makes a wider river with few, large bends. A low value makes a narrow river with many small bends. The flat ground beside the river also changes.
effect depth: A higher value makes a deeper river. The course and the floodplain stay the same.
effect asymmetry: The change is very small: less than 0.5 m in a river of 5 m depth. A higher value moves the deepest part to the outer side of a bend.
effect meander_steps: A higher value makes larger bends and more old bends beside the river. 0 keeps the river on its start line. A higher value also cuts a wider valley.
effect migration: How fast the bends grow. 0 gives no bends. A high value gives large bends and many old bends.
effect belt: Lower values keep the river near its start line, so the bends stay small. A higher value lets the bends go farther to the side.
effect wander: You see only small changes in the bends. With 0 the river has almost the same bends.
effect cutoffs: On: bends that touch are cut off and stay as old bends with water. Off: there are no old bends. With many steps the river then crosses itself.
effect bank_height: A higher value puts the water deeper below the flat ground, so the banks are higher. The river stays at the same place.
effect floodplain: A higher value makes more flat ground beside the river and cuts more of the hills. 0 leaves only the ground that the bends need.
effect valley: A low value makes steep walls beside the flat ground. A high value makes long, gentle valley sides and changes much more of the ground.
effect grade: 0 follows the ground along the river. 1 makes one smooth slope from the start to the end, and cuts deeper where the ground is high.
effect mask_depth: Changes only the Wear and Deposit masks. A higher value makes them darker. Use a high value to see where the cut is deepest.
effect sim_res: The size of the grid that finds the main valley and the bends. Another value gives other bends. 0 uses the setting of the build.
port height: Ground with a wide, gentle valley.
port guide: The course of the river. Each open line is one river. Without a wire, the river follows the main valley.
port reference: The river reads this ground and not Height, to find its valley and its levels. Its course can change.
port hardness: White is hard rock. It keeps the bends small and leaves more of the hills.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the river bed and its flat ground.
port water_depth: The depth of the river in metres. It is 0 on dry ground.
port water: The river and the old bends as a mask.
port direction: The direction of the water at each place in the river.
port floodplain: White on the flat ground beside the river, with a soft edge.
port oxbows: The old bends that the river left.
port wear: White where the node cut the ground.
port deposit: White where the node filled low ground.
port path: The final line of each river. You can use it as a Path.
port masks: The mask set with water, wear and deposit.
when: Use it to put one large river with bends into a wide, gentle valley. Use a Path at Guide when the river must go to an exact place.
not: Do not use it on steep mountains: the flat ground then cuts deep into the hills. Do not use it for many small streams. Water Bodies draws them.
similar water.water_bodies: Finds lakes and streams, and does not cut a river.
similar erosion.hydraulic_erosion: Cuts many valleys with rain. It makes no wide river bed.
similar path.profile_sweep: Cuts one shape along a line. The line does not get bends.
look: A river with bends lies in a flat band of ground. Old bends lie beside it.
try meander_steps: 0
try floodplain: 1000
try width: 150
<!-- /guide-page -->

## water.water_bodies
<!-- guide-page -->
how: The node fills each hollow until the water can flow out at the lowest place. Low ground at the map edge that is below the sea level becomes sea. Then it follows the rain down and draws a stream where enough water comes together.
effect sea: World sea level uses the level of the project. Custom level uses the Sea level of this node. No sea removes the sea, and only lakes and streams stay.
effect sea_level: Only when Sea is Custom level. A higher value puts more land below the sea. Low ground without a way to the map edge does not become sea.
effect flood: Fill basins fills all hollows. From point fills one hollow. Below level puts water on all ground below Flood level. Smooth over mask makes a lake inside the Flood mask.
effect flood_point: Only when Flood is From point. Selects the hollow that gets water. A point on a slope or on a top gives no lake.
effect flood_level: Only when Flood is Below level. A higher value puts more ground under water.
effect flood_edge: Only when Flood is Below level. On: only low ground that joins the map edge gets water. A closed hollow in the middle of the map stays dry.
effect min_depth: Only when Flood is Fill basins. A higher value removes the shallow lakes. The deep lakes stay the same.
effect min_area: Only when Flood is Fill basins. A higher value removes the small lakes. 0 also shows very small ones.
effect shape_depth: Only with a wire at Lake shapes. A higher value makes the drawn lakes deeper. Their edge stays the same.
effect stream_area: A low value makes many streams, also small ones. A high value leaves only the largest streams.
effect stream_width: A higher value makes wider streams that you see more clearly. In a view of the whole terrain, thin streams are hard to see.
effect stream_depth: A higher value makes the streams deeper in Water depth. The masks do not change.
effect flow_spread: Changes only the Flow mask, and only a little. Adaptive gives thinner lines on steep ground. Fixed spreads the lines more.
effect flow_accumulation: Changes only the Flow mask, and only a little. Stochastic gives a mask with small grains.
effect shore_band: Changes only Shore distance. A higher value measures farther from the shore. The water does not change.
effect sim_res: The size of the grid that finds the water. The large lakes stay almost the same. Small lakes and thin streams change. A higher value takes more time, and 0 uses the setting of the build.
port height: The final ground, after the erosion.
port dam: A wall in metres that the node adds to the ground. The lake behind it becomes larger.
port rain: Changes only the streams and the Flow mask. Dark areas give less water to them. The lakes do not change.
port lake_shapes: Each closed line becomes a lake. The node cuts the high ground inside it.
port flood_mask: The area of the lake. It works only when Flood is Smooth over mask.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the dam and the beds of drawn lakes. The water is not in this height.
port water_surface: The level of the water, and the ground where it is dry.
port water_depth: The depth of the water in metres. It is 0 on dry ground.
port water: All water: streams, lakes and sea.
port lakes: Only the lakes.
port sea: Only the sea.
port streams: Only the streams, as thin lines.
port fresh_water: Lakes and streams, without the sea.
port water_type: A number for each kind: 0 dry, 1 stream, 2 lake, 3 sea.
port flow: Shows the lines where the rain comes together, also under the lakes.
port shore_distance: The distance to the shore in metres. It is below 0 in the water.
port lake_id: One number for each lake.
port masks: The mask set with the water masks.
when: Use it near the end, after the erosion and the coast. Connect Water depth and Water type to Water Tint to color the water.
not: Do not use it to cut a river: it only shows where water lies. Do not use it for water that moves for a short time. Water Flow does that.
similar water.river_channel: Cuts one river with bends into the ground.
similar water.water_flow: Shows moving water after a time of rain. It takes more time.
similar datamaps.drainage_metrics: Shows wet ground. It makes no lakes.
look: The hollows are lakes and the low ground at the edge is sea. Thin streams go down to them.
try flood: level
try sea: none
try stream_area: 0.2
<!-- /guide-page -->

## datamaps.drainage_metrics
<!-- guide-page -->
how: The node lets rain run down the ground and counts the water at each point. Much water on gentle ground gives a high wetness. For the valley width it looks around for ground that is higher by the Depth.
effect depth: Changes only Valley width. A low value finds the small, narrow valleys. A high value measures between the large mountains, so the numbers are much higher.
effect max_width: Changes only Valley width. The highest number that the node gives. Plains and the highest tops get this number. The narrow valleys stay almost the same.
effect sim_res: A higher value finds thinner wet lines and narrower valleys, and takes more time. A low value gives wide, coarse shapes. 0 uses the setting of the build.
effect flow_spread: Changes only Wetness index, and only a little. Adaptive gives thinner wet lines on steep ground. Fixed spreads them more.
effect flow_accumulation: Changes only Wetness index, and only a little. Stochastic gives wet lines with small grains.
port height: The ground that the node measures.
port wetness: A number for each place. It was about 3 to 19 in the test. High numbers are wet valley floors, low numbers are dry tops and steep slopes.
port valley_width: The width of the valley at each place, in metres.
when: Use Wetness index to put plants or soil on wet ground. Use Valley width to find wide valley floors for a river, a road or fields.
not: Do not use it to make lakes or streams: Water Bodies does that. It does not change the ground.
similar water.water_bodies: Its Flow mask shows the streams.
similar datamaps.terrain_metrics: Measures other values of the ground shape.
similar datamaps.soil_cover: Selects the ground with soil.
look: The valley floors are bright and the tops are dark. The lines of water join as the branches of a tree.
try sim_res: 64
<!-- /guide-page -->

# 9. Climate, snow, ice and wind

## climate.climate
<!-- guide-page -->
how: The node makes one year of weather on a coarse grid. Air goes over the sea and takes up water. When it goes up at a mountain, it becomes cold and drops rain or snow.
effect season: Whole year gives the sum of all four seasons. In the test, summer had most of the rain and no snow. Winter had most of the snow and little rain.
effect latitude: A value far from 0 makes a colder climate with more snow. 0 is the equator: it is hot, there is much rain and no snow. Values below 0 are south of the equator.
effect grid: A higher value shows more detail in the rain map. The amount of rain stays about the same. 200 takes about 4 times as long as 100.
effect wind: Auto uses the usual winds for the latitude. Set direction lets you choose the wind with Wind from. The place and the amount of rain and snow change.
effect wind_from: Only when Wind is Set direction. Moves most of the rain and snow to another side of the mountains. 90 is a wind from the east, 270 from the west.
effect wind_strength: A higher value gives faster wind and more rain. A low value gives a drier land.
effect seed: Gives another year of weather. The amount of rain can change much: in one test it became less than half.
effect full_rain: Changes only Rain mask. A lower value makes more of the mask white. Use a lower value when the mask is too dark.
effect full_snow: Changes only Snowfall mask. A lower value makes more of the mask white, so Snow Cover puts down more snow.
effect map: Selects what the colored Map shows: rain, snow, temperature, wind speed, humidity or clouds. The other outputs do not change.
port height: The ground that the wind goes over. Use the large shape before the erosion.
port water: Shows where water is. Without a wire, ground below the sea level counts as water. More water changes where the rain falls.
port height: The same ground, with no change.
port rainfall: The rain in millimetres, for the season or the year.
port snowfall: The snow in millimetres of water, for the season or the year.
port temperature: The mean temperature in degrees C. High ground is colder.
port wind_speed: The mean wind speed in metres for each second. It is lower over land.
port wind_direction: The direction that the wind comes from, in degrees. 0 is north, 90 is east.
port humidity: White where the air holds much water.
port cloud_cover: White where there are many clouds.
port rain_mask: White where much rain falls. Connect it to Rain of Hydraulic Erosion.
port snowfall_mask: White where much snow falls. Connect it to Snowfall of Snow Cover.
port map: A colored weather map. You choose what it shows with Map.
when: Use it when the mountains must decide where rain and snow fall. Use it for a weather map of a large world, 200 km wide or more.
not: Do not use it for a small terrain. The node reads each smaller world as 200 km wide, so the weather does not fit its real size. You do not need it for simple snow on the tops: Snow Cover is enough.
similar climate.weather_state: Shows the weather at one time, and not the sum of a season.
similar aeolian.snow_cover: Puts snow on the ground from a height that you set.
look: Most rain and snow falls on the high ground. The sea and the low ground are drier.
try season: winter
try map: temperature
try latitude: 0
<!-- /guide-page -->

## climate.weather_state
<!-- guide-page -->
how: The node starts the weather two days before the time that you choose. Then it lets the air move over the sea and the mountains until that time. You see the weather of this one moment.
effect season: Selects the season of the moment. In the test, winter was about 9 degrees colder than summer, with snow on the high ground. South of the equator, summer is December to February.
effect day: Another day gives other weather. In the test, the end of summer was warmer than its start. A day after the end of the season counts as the last day.
effect time: Changes the temperature of the land most. In the summer test, 14 was about 4 degrees warmer than 4 at night. In winter the change is much smaller.
effect latitude: A value far from 0 makes the weather colder. 0 is the equator: it is hot, with more clouds and rain.
effect grid: A higher value shows smaller shapes in the clouds and takes more time. The weather stays almost the same.
effect wind: Auto uses the usual winds for the latitude and the season. Set direction lets you choose the wind with Wind from. The rain falls in other places.
effect wind_from: Only when Wind is Set direction. The direction that the wind comes from. 90 is a wind from the east. The amount of rain can change much.
effect wind_strength: A higher value gives faster wind. A low value gives slow wind and less rain.
effect seed: Gives other weather on the same day: other clouds, other rain and another temperature.
effect map: Selects what the colored Map shows: rain, temperature, wind speed, humidity, clouds or pressure. The other outputs do not change.
port height: The ground under the weather. Use the large shape before the erosion.
port water: Shows where water is. Without a wire, ground below the sea level counts as water.
port height: The same ground, with no change.
port temperature: The temperature in degrees C. High ground is colder.
port precipitation: Rain or snow at this moment, in millimetres for each hour. It is 0 where it is dry.
port wind_speed: The wind speed in metres for each second. It is lower over land.
port wind_direction: The direction that the wind comes from, in degrees. 0 is north, 90 is east.
port humidity: White where the air holds much water.
port cloud_cover: White where there are many clouds.
port pressure: The pressure of the air in hPa.
port snow_water: The snow on the ground, in millimetres of water. It is 0 on warm days.
port map: A colored weather map. You choose what it shows with Map.
when: Use it for a weather map of one day, for example a storm or a cold winter night. Change Seed until you like the clouds.
not: Do not use it to decide where forests or snow are. Climate gives the sum of a season for that. Do not use it for a world that is much smaller than 200 km.
similar climate.climate: Gives the rain and the snow of a season or a year.
look: The clouds and the rain are not even. The land has another temperature than the sea.
try map: temperature
try seed: 1
try day: 90
<!-- /guide-page -->

## water.water_flow
<!-- guide-page -->
how: Rain falls on the ground for a set time. The water runs to lower ground, comes together in lines and stays in the hollows. You see the water at the end of this time.
effect duration: A longer time puts more water in the hollows and the streams. With a short time you see only a thin film on the slopes. A long time also takes more time to calculate.
effect rain_rate: A higher value gives deeper water and more white in the mask. With 0 and no water at the start, the ground stays dry.
effect initial_depth: Puts water on the ground before the rain starts. A higher value makes larger and deeper lakes. All ground that had water is white in Wetted.
effect infiltration: Water that goes into the ground. A higher value leaves less water. When it is the same as Rain rate, the ground stays dry.
effect roughness: A higher value makes the water slower, so more water stays on the slopes. A low value makes fast water that goes into the hollows sooner.
effect open_edges: On: water leaves the map at its edges. Off: it stays, so the hollows near the edges hold more water. The change is small when the water runs to the middle of the map.
effect sea: On: ground below the sea level of the world is full of water. Off: this ground starts dry and gets only rain.
effect wet_depth: Changes only the masks. A low value also shows thin water, so much of the map becomes white. A high value shows only the deep water.
effect sim_res: A higher value shows thinner streams, but the time grows very fast. In the test, 256 took about 9 times as long as 128. A low value gives round, coarse spots of water.
port height: The ground that the water runs over. Use it after the erosion.
port rain: Where the rain falls. Black areas get no rain.
port water: Where water is at the start. It works only when Initial depth is more than 0.
port water_surface: The level of the water, and the ground where it is dry.
port water_depth: The depth of the water in metres, at the end of the time.
port velocity: The speed and the direction of the water at each place.
port water: Where water is at the start. It works only when Initial depth is more than 0.
port wetted: White on all ground that the water reached, also when it is dry again.
port masks: The mask set with the water mask and the water depth.
when: Use it to show a storm, a flood or wet ground after rain. Connect Rain mask of Climate to Rain to use your own weather.
not: Do not use it to make lakes that stay: Water Bodies is much faster. Do not use a high Simulation resolution, because it can take more than an hour. It does not cut the ground.
similar water.water_bodies: Finds lakes, sea and streams that stay.
similar erosion.hydraulic_erosion: Lets water cut the ground.
similar datamaps.drainage_metrics: Shows which ground stays wet.
look: Many small spots and lines of water lie in the hollows. The tops are almost dry.
try wet_depth: 0.02
try rain_rate: 10
<!-- /guide-page -->

## aeolian.snow_cover
<!-- guide-page -->
how: Snow falls on the high ground. More snow stays in hollows and less on ridges. Snow slides down from steep slopes, and it melts on the warm, low ground.
effect snowfall: A higher value makes deeper snow. The area with snow becomes only a little larger.
effect snow_line: A higher value leaves snow only on the highest ground. A low value covers almost all of the map.
effect transition: A low value makes a clear line between snow and no snow. A high value makes a wide, soft change, and some snow also lies lower down.
effect slope_limit: A higher value keeps snow on steeper ground, so more of the mountain is white. A low value leaves more bare rock.
effect concavity: 0 gives more even snow. A higher value puts more snow in the hollows and leaves the ridges bare.
effect concavity_scale: The size of the hollows that collect snow. A low value uses only small hollows. A high value uses large valleys, and in the test less of the map was white.
effect iterations: You see almost no change with normal snow. With very deep snow, a higher value lets the snow slide farther.
effect temperature: A higher value melts more snow. It melts first on the low ground. Below 0 there is less melting, and at -5 there was none in the test.
effect melt_days: 0 turns off the melting. More days melt more snow on the low ground. When Temperature is 0 or less, the change is small.
effect aspect: You see it only when snow melts. A higher value melts more snow on the slopes that face the sun. The change is small.
effect sun_azimuth: You see it only when snow melts and Aspect is more than 0. It moves the melting to other slopes. 180 is a sun in the south.
effect softness: 0 leaves the snow in small, deep spots with bare ground between them. A higher value spreads the snow into a smooth cover. The amount of snow stays the same.
effect detail: Only when the view or the build is finer than Simulation resolution. It moves the snow a little on fine slopes. The change is small.
effect mask_depth: Changes only the Snow and Avalanche deposit masks. A low value also makes thin snow white. A high value shows only deep snow.
effect sim_res: A higher value puts the snow into finer hollows and takes much more time. The snow also becomes a little thinner. 0 uses the setting of the build.
port height: The final ground, after the erosion.
port snowfall: Makes less snow where the mask is dark. White gives all of the snow. Connect Snowfall mask of Climate.
port area: Where snow can fall. Black parts get no snow.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the snow on it.
port snow_depth: The depth of the snow in metres.
port snow: White where the snow is deep. Use it to color the snow white.
port melt_water: The depth of the snow that melted, in metres.
port avalanche_deposit: White where snow slid down and stopped.
port masks: The mask set with the snow mask and the snow depth.
when: Use it for high mountains or a winter picture. Put it after the last erosion node, and use the Snow mask for the color.
not: Do not use it before the erosion, because rain then cuts the snow. Do not use it when you only want a white color on the tops: Band Select and Color Layers are faster.
similar ice.ice_flow: Makes thick ice that fills the valleys.
similar basic.band_select: Selects the high ground, but puts nothing on it.
look: The high ground is white and the steep rock faces stay bare. The change stops near the Snow line.
try snow_line: 500
try temperature: 10
try slope_limit: 25
<!-- /guide-page -->

## ice.pack_ice
<!-- guide-page -->
how: The node finds all ground that is below the water level. There it puts flat ice plates on the water. The depth of the water decides the size of each plate.
effect use_sea_level: On uses the sea level of the world. Off uses the Water level of this node.
effect water_level: Only when Use sea level is off. A higher value puts the ice higher, and more of the low ground gets ice.
effect coverage: A higher value makes more plates. With 1 only the lines between the plates stay open. With 0.2 a few single plates float on the water.
effect plate_size: A higher value makes larger plates in deep water. A low value makes many small plates.
effect shore_size: The size of the plates in shallow water. You see it best near the shore. It also changes the pattern of all other plates.
effect shore_depth: A higher value brings the small plates farther out into the sea. A low value leaves small plates only at the shore.
effect gap: A higher value makes wider open lines between the plates. 0 closes them almost fully.
effect freeboard: A higher value lifts the ice higher above the water and makes the ice thicker. The pattern stays the same.
effect roughness: 0 makes all plates equally high and flat. A higher value makes plates of different height, with a small tilt.
effect seed: Gives another pattern of plates. A higher value is not better.
port height: Ground with a sea or a lake.
port area: Where ice can be. Black areas stay open water.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port fx.mask: Shows the ice in Height only where the mask is white. The Ice mask does not change. Use Area when the color must fit.
port height: The same ground with the ice on the water. Between the plates you see the ground below the water.
port ice: White on the ice plates. Use it for a white or blue color.
port ice_depth: The thickness of the ice in metres. It is about 10 times the height above the water.
port plate_id: Another number for each plate, from 0 to 1. Use it to give each plate its own gray or blue.
port masks: The mask set with the ice mask and the ice depth.
when: Use it for a cold sea or a frozen lake. Put it near the end, after Coastline Shaper and Snow Cover.
not: Do not use it for ice on mountains: Ice Flow does that. It does nothing on a map without water. The plates are hard to see when they are smaller than a few pixels.
similar ice.ice_flow: Makes glaciers on the land.
similar aeolian.snow_cover: Puts snow on the land, not on the water.
look: The sea is full of plates with thin dark lines between them. The land does not change.
try coverage: 1
try plate_size: 200
try gap: 30
<!-- /guide-page -->

## ice.ice_carve
<!-- guide-page -->
how: Ice grows on the high ground and moves down the valleys. Where it moves, it cuts the rock. This happens in some rounds, and then the ice goes away.
effect epochs: More rounds cut deeper valleys with steeper walls, and take more time. With 1 the ground changes much less.
effect years: A longer time lets the ice go farther down, so more of the ground is cut. A short time cuts only the high ground.
effect coverage: A higher value puts ice on more of the map, and more of the ground is cut. A low value cuts only near the highest tops.
effect flow_depth: A higher value makes thicker ice that covers more ground and cuts wider areas. Thin ice cuts only small lines.
effect downcutting: A higher value cuts deeper and makes steeper walls. A low value leaves the ground almost as it was.
effect rock_hardness: A higher value makes hard rock, so the ice cuts less. A low value cuts more.
effect widen: A higher value makes much wider valleys and cuts more of the ground. The change from 0 to 150 is small.
effect moraine: 0 takes all cut rock away. A higher value leaves more of it as hills beside the ice and at the ends of the valleys.
effect polish: Only when the view or the build is finer than Simulation resolution. A higher value makes the cut rock smoother. 0 keeps all small bumps.
effect mask_depth: Changes only the masks. A low value makes more of Wear and Deposit white. A high value shows only the deepest cuts.
effect sim_res: Changes the result much. A low value makes softer ground and puts ice on more of the map. A higher value makes thinner ice and takes more time. 0 uses the setting of the build.
port height: Mountains with valleys.
port hardness: White is hard rock. The ice cuts less there.
port accumulation: Where snow becomes ice. Dark areas make less ice.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground after the ice is gone.
port wear: White where the ice cut the rock.
port flow_depth: The thickness of the ice in the last round, in metres.
port coverage: White where ice was in the last round.
port deposit: White where the ice left loose rock.
port masks: The mask set with the ice, wear and deposit masks.
when: Use it on high mountains, to make old glacier valleys. Put it after Hydraulic Erosion, because the ice needs valleys to follow.
not: Do not use it for low hills or a desert. Do not use it when you want to see the ice: it leaves only the ground. Use Ice Flow for the ice.
similar ice.ice_flow: Shows the ice, and does not cut the rock.
similar erosion.hydraulic_erosion: Cuts narrow valleys with water.
similar erosion.cut_deepen: Makes present valleys deeper.
look: The high valleys are deeper and their walls are steeper. Low hills of loose rock lie beside them.
try epochs: 1
try downcutting: 120
try widen: 600
<!-- /guide-page -->

## ice.ice_flow
<!-- guide-page -->
how: Snow becomes ice above the Equilibrium line. The ice moves down the valleys and melts below the line. The node lets this go on for some hundred years and then shows the ice.
effect ela: A lower value makes much more ice, and it fills the valleys. A higher value leaves small glaciers near the tops.
effect balance_gradient: A higher value makes more ice above the line and melts more below it. A low value makes thin ice.
effect max_accumulation: A higher value makes thicker ice on the high ground. A low value makes thin ice and leaves more rock free.
effect years: More years make thicker ice that goes farther down. With 50 years you see only thin ice. More years also take more time.
effect softness: A higher value makes the ice faster and thinner. A low value makes slow, thick ice that covers more ground.
effect sliding: A higher value makes the ice faster and a little thinner. The change is small.
effect crevasse_strain: Only the cracks change. A low value makes more cracks. A high value leaves only a few.
effect crevasse_spacing: The distance between the cracks. You see cracks only when this value is larger than about 4 pixels. Use a higher value on a large world.
effect crevasse_depth: A higher value makes deeper cracks in the ice. 0 leaves the ice smooth. The Crevasses mask does not change.
effect seed: Moves the cracks to other places. The ice stays the same.
effect mask_depth: Changes only the Ice mask. A higher value shows only the thick ice as white.
effect sim_res: Changes the result much. A low value makes thick, wide ice. A higher value makes thinner ice in narrow valleys and takes more time. 0 uses the setting of the build.
port height: Mountains with valleys.
port accumulation: Where snow becomes ice. Dark areas make less ice.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the ice on it.
port ice_depth: The thickness of the ice in metres.
port ice: White where the ice is thick.
port speed: The speed of the ice in metres for each year. It is highest on steep ground.
port crevasses: White where the ice has cracks. It is black when the cracks are too small for the pixels.
port masks: The mask set with the ice mask and the ice depth.
when: Use it to put glaciers into high valleys. Use it after Ice Carve, because the ice then lies in valleys that fit. Use the Ice mask for the color.
not: Do not use it for a thin white cover: Snow Cover does that. Do not use it when all ground is below the Equilibrium line, because then no ice grows.
similar ice.ice_carve: Cuts the valleys, and leaves no ice.
similar aeolian.snow_cover: Puts thin snow on the high ground.
similar ice.pack_ice: Puts ice plates on water.
look: Smooth ice fills the high valleys. The sharp tops stand above it.
try ela: 500
try years: 50
<!-- /guide-page -->

## aeolian.wind_sand
<!-- guide-page -->
how: The wind takes sand from the ground and puts it down again a short way ahead. Behind a high place the wind is weak, so more sand stays there. In this way small piles become dunes.
effect wind_from: The direction that the wind comes from. The dunes stand across the wind, so they turn with this value.
effect sand_depth: A higher value makes high, long dunes and covers the ground. With a very low value you see almost no dunes.
effect iterations: A low value makes many small, close waves. A higher value makes few large dunes with bare ground between them, and takes more time.
effect hop_length: How far the sand jumps. A low value makes small, close dunes. A high value makes wide, soft hills with much space between them.
effect catch_sand: A low value makes higher dunes with more bare ground between them. A high value makes lower dunes that are closer together.
effect catch_bare: The change is smaller than with the other settings. A low value leaves more bare ground between the dunes.
effect shadow_angle: A low value makes a long quiet area behind each dune, so there are fewer and longer dunes. A high value makes only low, soft waves.
effect slip_angle: A low value makes low, soft hills, because the sand slides away. A high value makes steeper dunes.
effect ripple_height: Makes small waves on the dunes higher. You see them only when Ripple spacing is larger than about 4 pixels.
effect ripple_spacing: The distance between the small waves. Use a higher value on a large world, because small waves do not show there.
effect mask_depth: Changes only the sand mask in Masks. A low value also makes thin sand white.
effect seed: Gives other dunes of the same kind. A higher value is not better.
effect sim_res: Gives other dunes of about the same size. A higher value makes finer edges and takes more time. 0 uses the setting of the build.
port height: The ground under the sand. Low, soft hills are best.
port sand: The depth of sand that is there before the wind starts, in metres. The node adds it to Sand depth.
port collect: Places that hold sand, for example plants. In the test, white areas had about 3 times more sand than the other ground.
port block: Walls that stop the sand. The sand collects at them.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the dunes on it.
port sand_depth: The depth of the sand in metres. It is 0 on bare ground.
port bedrock: The ground without the sand.
port shadow: White on the quiet ground behind the dunes.
port slip_face: White on the steep sides of the dunes.
port masks: The mask set with the sand mask and the sand depth.
when: Use it for a desert or for sand behind a beach. Use Noise with a low Amplitude below it.
not: Do not use it to change high mountains: the dunes are much lower than they are. To put sand only on the low ground, use Mask Blend after it.
similar surface.surface_style: Gives the ground a complete surface look in one node.
similar aeolian.snow_cover: Puts snow on high ground. The wind does not move it.
look: Long dunes stand across the wind. One side is gentle and the other side is steep.
try wind_from: 0
try sand_depth: 40
try iterations: 50
<!-- /guide-page -->

# 10. Plants, rocks and roads

## life.mask_collector
<!-- guide-page -->
how: The node takes up to six mask sets and gives one set. When two sets have a mask with the same name, the whiter value wins. Depths with the same name are added. The order of the inputs does not matter. It has no settings.
port masks: The first mask set, for example Masks of Snow Cover.
port masks_2: The second mask set, for example Masks of Water Bodies.
port masks_3: The third mask set. Leave it open when you do not need it.
port masks_4: The fourth mask set. Leave it open when you do not need it.
port masks_5: The fifth mask set. Leave it open when you do not need it.
port masks_6: The sixth mask set. Leave it open when you do not need it.
port masks: All masks in one wire. Connect it to Mask Split, or to the Masks input of the next node.
when: Use it when masks come from two or more nodes and you want one wire. Use it to join the snow of two Snow Cover nodes.
not: Do not use it for one mask set. Do not use it when the nodes follow each other in one line. The Masks input of the next node does the same.
similar life.mask_split: Does the opposite: it takes single masks out of a set.
similar color.color_layers: Puts colors together with a mask for each color.
look: The one wire has the snow and the water. Mask Split after it gives both masks.
<!-- /guide-page -->

## life.mask_split
<!-- guide-page -->
how: A mask set is one wire with many masks. Each mask has a name. The node gives each usual mask its own output. A mask that is not in the set is black, and its depth is 0.
effect key: Selects the mask for the Selected output. The other outputs do not change. An empty field makes Selected black. Write a usual name, such as snow, or a name that starts with user. For example, write user.species.oak. Another word stops the node with an error.
port masks: The mask set. Many nodes have an output with the name Masks, for example Snow Cover, Water Bodies and Plant Cover.
port snow: White where snow lies.
port snow_depth: The depth of the snow, in metres.
port water: White where water is: sea, lakes and streams.
port water_depth: The depth of the water, in metres.
port fresh_water: White on lakes and streams, but not on the sea. Connect it to Fresh water of Plant Cover.
port sea: White on the sea.
port sand: White where sand lies.
port sand_depth: The depth of the sand, in metres.
port ice: White where ice lies.
port ice_depth: The depth of the ice, in metres.
port debris: White where loose rock lies.
port debris_depth: The depth of the loose rock, in metres.
port trees: White where many trees grow.
port vegetation: White where many plants of any kind grow.
port wear: How much rock the water took away, in metres.
port deposit: How much loose material the water put down, in metres.
port flow: High where much water flows.
port depth: All depths in the set added together, in metres. For example, snow and water.
port selected: The mask with the name that you write in Key.
when: Use it to get one mask from a node that gives only a set. Use it to get one plant from Plant Cover by its name.
not: Do not use it when the first node has the mask as its own output. Connect that output directly.
similar life.mask_collector: Does the opposite: it puts mask sets together.
similar basic.band_select: Makes a new mask from the height or the slope.
look: The Snow output is white where the snow lies. An output without a mask in the set is all black.
try key: snow
<!-- /guide-page -->

## life.plant_cover
<!-- guide-page -->
how: High ground is cold and flat ground is wet. Each plant has a best temperature and a best wetness. It grows where the ground is near these values and not too steep. Trees give shade, so fewer small plants grow under them. No plants grow below sea level.
effect biome: Changes the plants and the climate. Boreal is dark green, with pale plants on high ground. Arid is yellow-brown and has low plants. Tropical has the tallest trees. Alpine leaves most low ground thin.
effect warmth: A higher value moves the plants up the mountain. The low ground becomes too hot and loses plants. A lower value fills the low ground and makes the tops bare. 6 degrees is already a large change.
effect lapse: A higher value makes high ground colder, so the tops lose plants. With 0, the height does not change the temperature. The low ground stays almost the same.
effect rainfall: The plants cover most ground at a middle value. A low value gives thin, low plants. A very high value also removes plants, because the ground becomes too wet for them.
effect wet_gain: A higher value makes a larger difference between wet and dry ground. In a dry climate, wet ground gets more plants. In a wet climate, it becomes too wet and loses plants.
effect water_gain: Only when Fresh water has a wire. A higher value makes the ground near lakes and rivers wetter. In a dry climate, green areas grow along the water. In a wet climate the change is small.
effect wet_scale: Only when Wetness has no wire. A low value shows each small flat place. A high value makes the plant pattern smoother. In a far view the change is very small.
effect water_reach: Only when Fresh water has a wire. A higher value makes the green area along the water wider.
effect amount: A higher value gives more plants. A low value makes the cover thin and lets more ground show.
effect shade: A higher value removes small plants under the trees, and the color becomes darker. With 0, more shrubs and grass grow. The trees do not change.
effect spacing: Changes only the plant points and the crowns in a near view. Half the value gives four times more points. The color and the masks stay the same. A small value in a large world gives no points. Then the node shows a notice.
effect seed: Puts the plant points at other places. The number of points stays about the same. The color and the masks do not change.
port height: The ground where the plants grow. Use the final height.
port wetness: White is wet ground. Without a wire, flat ground is wet.
port water: White where rivers and lakes are. No plants grow in the water. The ground near it becomes wetter.
port snow: White where snow lies. No plants grow there.
port sand: White where sand lies. No plants grow there.
port dead_zone: White where nothing must grow. Connect Paint Mask to draw this area.
port masks: A mask set from an earlier node. The node only adds its plant masks to them. Snow in this set does not remove plants. Use the Snow input for that.
port density: White where plants cover all of the ground. Use it as the mask for Colour in Color Layers.
port biome: The number of the plant that covers most ground. 0 is bare ground.
port canopy_height: The height of the plants above the ground, in metres. In a far view it is an average.
port color: The mixed color of the plants. It is transparent where nothing grows.
port points: One point for each plant, with its size and its kind. Connect it to Output to write a file.
port masks: The mask set with all plants, the trees, and one mask for each plant.
port species_0: Where the first plant of the biome grows. In Temperate it is oak.
port species_1: Where the second plant grows. In Temperate it is beech.
port species_2: Where the third plant grows. In Temperate it is pine.
port species_3: Where the fourth plant grows. In Temperate it is hazel.
port species_4: Where the fifth plant grows. In Temperate it is heather.
port species_5: Where the sixth plant grows. In Temperate it is fern.
port species_6: Where the seventh plant grows. In Temperate it is grass. In Arid it is black.
port species_7: Where the eighth plant grows. In Temperate it is moss. In Tropical, Arid and Mediterranean it is black.
when: Use it near the end, after erosion, water and snow. Use it to give the terrain plant colors. Use it to write plant points for a game engine.
not: Do not use it when you want to set each plant yourself. Habitat Layers does that. Do not connect the height before erosion, because the plants then stand at wrong places.
similar life.habitat_layers: Uses your own table of plants and gives one mask for each plant layer.
similar color.palette_map: Its Natural mode also paints green ground, but it makes no plants and no points.
look: The low and gentle ground is green. The tops and the steep walls have other plants or none.
try biome: arid
try warmth: 4
try amount: 0.3
<!-- /guide-page -->

## life.habitat_layers
<!-- guide-page -->
how: The node uses the same rules as Plant Cover: temperature, wetness and slope. You write the plants in a table. Each plant is in a layer, and a taller layer gives shade to the layers below it. An empty table gives trees, shrubs and grass.
effect species: Your own plants, up to four in each of four layers. Each row sets a name, a layer, the best climate, the largest slope, a height and a color. Layer 0 in the table is the tallest and goes to the Layer 1 output. A layer without a plant is black. Use a name only once, with small letters.
effect temp_sea: The temperature at sea level. With 0 the trees almost disappear from the high ground and the cover becomes thin. With 20 the low ground loses most plants and they stay on the mountain. Near 30 almost nothing grows with the usual table.
effect lapse: A higher value makes high ground colder, so the tops lose plants. With 0, the height does not change the temperature.
effect rainfall: The usual trees grow best at a middle value. A low or a very high value removes most trees. The grass changes less.
effect wet_gain: A higher value makes a larger difference between wet and dry ground. With the usual table and Rainfall, 1 makes flat ground too wet and removes most trees there.
effect water_gain: Only when Fresh water has a wire. A higher value makes the ground near the water wetter. The change is only in a line along the shore.
effect wet_scale: Only when Wetness has no wire. A high value makes the plant pattern smoother. A low value shows each small flat place.
effect water_reach: Only when Fresh water has a wire. A higher value makes the wet area along the water wider.
effect dead_zone_weight: Only when Dead zone has a wire. 1 removes all plants in the white area. 0.5 leaves a thinner cover. 0 ignores the input.
effect water_weight: Only when Fresh water has a wire. 1 removes all plants from the water. 0 lets plants grow in the water, for example reeds.
effect sand_weight: Only when Sand has a wire. 1 removes all plants from the sand. The default leaves a thin cover. 0 ignores the sand.
effect snow_weight: Only when Snow has a wire. 1 removes all plants from the snow. 0.5 leaves a thinner cover. 0 ignores the snow.
effect amount: A higher value gives more plants in all layers. A low value makes the cover thin.
effect shade: A higher value removes shrubs and grass under the trees. With 0 they grow under the trees too. The tallest layer does not change.
effect spacing: Changes only the plant points. Half the value gives four times more points. The masks stay the same. A small value in a large world gives no points. Then the node shows a notice.
effect seed: Puts the plant points at other places. The masks do not change.
port height: The ground where the plants grow. Use the final height.
port wetness: White is wet ground. Without a wire, flat ground is wet.
port water: White where rivers and lakes are. Water weight sets how many plants grow there.
port snow: White where snow lies. Snow weight sets how many plants grow there.
port sand: White where sand lies. Sand weight sets how many plants grow there.
port dead_zone: White where nothing must grow. Dead zone weight sets how strong this is.
port masks: A mask set from an earlier node. The node only adds its plant masks to them. They do not remove plants.
port layer_0: Where the tallest plants grow. With the usual table these are the trees.
port layer_1: Where the plants of the second layer grow. With the usual table these are the shrubs.
port layer_2: Where the plants of the third layer grow. With the usual table this is the grass.
port layer_3: Where the plants of the fourth layer grow. It is black with the usual table.
port points: One point for each plant, with its size and its kind. Connect it to Output to write a file.
port density: White where plants of any layer cover all of the ground.
port masks: The mask set with all plants, and one mask for each layer and each plant.
when: Use it when you know which plants you want. Use it to put separate trees, shrubs and grass on the ground in a game engine.
not: Do not use it when you want only a quick green color. Plant Cover has ready plants and a color output. This node has no color output.
similar life.plant_cover: Has six ready sets of plants and also gives a color.
similar datamaps.soil_cover: Shows where soil lies, without plants.
look: Trees stand on the low and gentle ground. Shrubs and grass go higher and stand on steeper ground.
try temp_sea: 0
try amount: 0.3
<!-- /guide-page -->

## route.road_network
<!-- guide-page -->
how: The node links the towns, and large and near towns come first. It finds an easy way that goes around steep ground and water. A new road uses an old road when that is cheaper. The result is lines. Route Grade makes the road surface from them.
effect drawn_towns: Each point that you draw is a town. The width of the point is the size of the town. Each new town gets a road, and the other roads can then take another way. More towns do not always give longer roads. Without towns there are no roads.
effect neighbours: A low value gives fewer links. In the example, 1 gave almost the same roads as 3. With 8 the roads became almost two times longer. All towns stay connected.
effect detour: A higher value gives fewer roads, because a longer way over old roads is good enough. A low value lets the node build more short ways. In the example, 0 and 30 gave the same roads.
effect reuse: A low value makes new roads join the old ones. With 1 each link can get its own road, and many roads run side by side. In the example the roads became almost three times longer.
effect max_grade: A low value makes long roads with many bends around steep ground. A high value lets the roads go more directly over the hills. With 2 the roads were almost three times longer than with 20.
effect grid_res: A low value gives rough roads that can miss a good way. A high value follows the ground better and takes more time. The ways can change.
port towns: Points that are towns. The size of a point is the size of the town. You can use it together with Drawn towns.
port height: The ground for the roads. Without a wire the ground is flat, and the roads are almost straight.
port roads: The lines of the roads. Connect them to Route of Route Grade.
when: Use it to connect many towns without drawing each road. Use it before Route Grade.
not: Do not use it for one road with a fixed way. Draw that road with Path. Do not expect a change of the ground, because this node only makes lines.
similar path.path: You draw each line yourself.
similar route.route_grade: Makes the road surface in the ground from these lines.
look: The roads go around the mountains, and small roads join the main roads.
try max_grade: 20
try reuse: 1
try neighbours: 8
<!-- /guide-page -->

## route.route_grade
<!-- guide-page -->
how: The node puts a road on the ground along each line. It makes the road smooth and not too steep. Where the ground is higher, it cuts into the ground. Where the ground is lower, it fills the ground. Banks join the road to the land.
effect width: A higher value makes a wider road. More ground is cut and filled.
effect shoulder: A higher value makes a wider strip at each side of the road. More ground is cut. The Surface mask does not change.
effect crossfall: A higher value makes the sides of the road lower than its centre. The road becomes like a low roof. With 0 the road is flat from side to side.
effect max_grade: A low value makes the road less steep, so it cuts and fills more ground. A value above the real slope of the road changes nothing.
effect smooth_length: A high value makes the road go more evenly over the bumps, with deeper cuts and higher banks. With 0 the road follows small bumps.
effect follow: With 1 the road follows the ground and cuts little. With 0 the road goes in a straight slope from end to end. Then the cuts become very deep. In the example they were up to 34 m.
effect corner_round: A higher value makes sharp corners of the road rounder. It changes nothing on a line that is already smooth.
effect cut_slope: A low value makes a wide, gentle bank above the road. A high value makes a narrow, steep bank.
effect fill_slope: A low value makes a wide, gentle bank below the road. A high value makes a narrow, steep bank.
effect ditch_depth: A higher value makes a deeper ditch at the side of the road where it cuts into the ground. 0 gives no ditch. You see it only in a near view.
effect ditch_width: A higher value makes a wider ditch and moves the bank away from the road. With 0 the bank starts at the road.
effect max_influence: The ground does not change farther from the road than this. It matters only for deep cuts and high banks. A low value then stops the bank early and makes a steep step.
effect assist_curve: Only for the Assist route button. It selects the line, when the route has more than one. The button adds a new Path node. Connect that node to Route to see the new road.
effect assist_from: Only for the Assist route button. The new way starts at this point of the line. The ground does not change before you use the button.
effect assist_to: Only for the Assist route button. The new way ends at this point of the line. The ground does not change before you use the button.
port height: The ground for the road.
port route: The lines of the roads. Connect Path, or Roads of Road Network.
port fx.mask: The ground changes only where the mask is white. The Surface, Shoulder, Cut and Fill masks still show the full road.
port height: The ground with the road in it.
port surface: White on the road. Use it to color the road.
port shoulder: White on the strips at the two sides of the road.
port cut: White where the node took ground away. It is fully white from a depth of 0.5 m.
port fill: White where the node added ground. It is fully white from a depth of 0.5 m.
port route_out: The line of the road with its new heights. Connect it to another node that uses lines.
when: Use it after Path or Road Network, to build roads that fit into the ground. Use the Surface mask to color the roads.
not: Do not use it for a river. River Channel does that. Do not expect bridges or tunnels. Do not look for a narrow road in a far view. It is smaller than one pixel there.
similar path.profile_sweep: Puts a shape that you draw along a line, for example a wall or a ditch.
similar path.flatten_area: Makes the ground flat inside a closed line.
look: Go closer. The road is a smooth strip, with a bank where it cuts into a hill.
try width: 60
try follow: 0
try max_grade: 3
<!-- /guide-page -->

## life.rock_scatter
<!-- guide-page -->
how: The node puts single rocks on the ground. In the Talus setting they start on steep ground and roll down to its foot. In the Channel setting they start in low lines, where streams can run. It is a simple form of Fragment Scatter.
effect setting: Talus puts rocks on steep ground and at its foot. Channel puts flat, round rocks in hollows and none on very steep ground.
effect spacing: A higher value gives fewer rocks that stand farther apart. A low value gives many rocks. In the example, 3 m gave about seven times more rocks than 8 m.
effect amount: A higher value gives more rocks. With 0 there are none.
effect size: A higher value makes larger and higher rocks. The number of rocks stays the same. Large rocks can cover all of the slope.
effect size_variation: With 0 all rocks have the same size. With 1 there are very small rocks and rocks of two times the size.
effect embed: A higher value puts the rocks deeper into the ground, so they look lower. With 0 they lie on the ground.
effect color_a: The color of the darkest rocks. It changes only the Colour output.
effect color_b: The color of the lightest rocks. It changes only the Colour output.
effect seed: Puts the rocks at other places. The number stays about the same.
port height: The ground for the rocks.
port density: Rocks start only where the mask is white. Gray ground gets fewer rocks. Rocks can roll out of the white area.
port masks: A mask set from an earlier node. The node adds the rock masks to them.
port height: The ground with the rocks on it.
port debris: White where a rock lies. Use it to color the rocks. In a far view it is a soft gray.
port debris_depth: How high the rocks stand above the ground, in metres.
port color: The color of the rocks. It is transparent where there is no rock.
port points: One point for each rock, with its size and direction. Connect it to Output to write a file.
port masks: The mask set with the rocks and their depth.
when: Use it below cliffs, and in stream beds. Use it near the end, after erosion.
not: Do not use it for a smooth slope of small stones. Talus Apron makes that. Do not look for the rocks in a far view. A rock smaller than one pixel only lifts the ground a little.
similar life.fragment_scatter: Has more settings, for example the shape and the rolling.
similar rock.rock_masses: Puts very large rocks with flat sides on the ground.
similar erosion.talus_apron: Makes a smooth slope of loose rock below cliffs.
look: Go closer. Single rocks lie on the steep ground and at its foot.
try size: 30
try setting: channel
<!-- /guide-page -->

## life.fragment_scatter
<!-- guide-page -->
how: The node puts single pieces of rock on the ground. Each piece starts at a place that Distribution selects. Then it rolls down while the ground is steep. At the end it lies on the slope and goes a little into the ground.
effect spacing: A higher value gives fewer pieces that stand farther apart. A low value gives many pieces. In the example, 3 m gave about four times more pieces than 6 m.
effect amount: A higher value gives more pieces. With 0 there are none. Near 1 the number changes only a little.
effect size: A higher value makes larger and higher pieces. The number stays the same. Large pieces can cover all of the slope.
effect size_variation: With 0 all pieces have the same size. With 1 there are very small pieces and pieces of two times the size.
effect type: Boulders are round. Blocks have flat sides and are the highest. Slabs are thin and lie flat. Mixed uses all three.
effect flatness: A higher value makes higher pieces with the same width. A low value makes flat pieces.
effect distribution: Even puts pieces everywhere. Steep ground puts them on slopes. Flat ground puts them on level land. Hollows and channels puts them in low places.
effect friction: A low value lets the pieces roll farther, so they lie below the slope. A high value keeps them on the slope where they start.
effect roll: The longest way that a piece can roll. With 0 the pieces stay where they start. A larger value than the slope needs changes almost nothing.
effect embed: A higher value puts the pieces deeper into the ground, so they look lower. With 0 they lie on the ground.
effect color_a: The color of the darkest pieces. It changes only the Colour output.
effect color_b: The color of the lightest pieces. It changes only the Colour output.
effect seed: Puts the pieces at other places. The number stays about the same.
port height: The ground for the pieces.
port density: Pieces start only where the mask is white. Gray ground gets fewer pieces. Pieces can roll out of the white area.
port masks: A mask set from an earlier node. The node adds the rock masks to them.
port height: The ground with the pieces on it.
port debris: White where a piece lies. Use it to color the pieces. In a far view it is a soft gray.
port debris_depth: How high the pieces stand above the ground, in metres.
port color: The color of the pieces. It is transparent where there is no piece.
port points: One point for each piece, with its size and direction. Connect it to Output to write a file.
port masks: The mask set with the pieces and their depth.
when: Use it for blocks below a cliff, stones on a plain or slabs on a slope. Use Density to put them in one area.
not: Do not use it first for usual rocks below cliffs. Rock Scatter is easier. Do not look for the pieces in a far view. A piece smaller than one pixel only lifts the ground a little.
similar life.rock_scatter: Has fewer settings and two ready set-ups.
similar surface.rock_joints: Breaks the ground itself into blocks.
look: Go closer. Pieces of different shapes lie on the steep ground.
try size: 30
try distribution: even
<!-- /guide-page -->

# 11. Measure the terrain

## datamaps.occlusion
<!-- guide-page -->
how: Each point looks around in all directions. Hills near it hide a part of the sky. The mask is white where the point sees all of the sky, and dark where it sees less.
effect radius: How far each point looks. A low value makes only small, narrow hollows dark. A high value also makes wide valleys darker. A value below the size of one pixel gives a white mask.
effect more_directions: On looks in more directions and takes more time. In the example you do not see the change.
effect contrast: A higher value makes the dark places darker. White places stay white. A value below 1 makes the mask paler.
port height: The ground to measure.
port mask: White on tops and open ground, darker in valleys and below cliffs.
when: Use it to make the valleys of a color map darker. Use it to find protected hollows, for example for moss or soil.
not: Do not use it for the shadow of the sun. Sun Shadow does that. Do not use it to find only valley floors. Feature Select gives a clearer mask.
similar datamaps.curvature: Shows how the ground bends. It looks only at a small area.
similar datamaps.sun_shadow: Shows the shadow of the sun at one time.
similar render.light_bake: Makes light and shadow in color for a finished picture.
look: The tops are white. The narrow valleys are gray.
try contrast: 3
try radius: 4000
<!-- /guide-page -->

## datamaps.sun_exposure
<!-- guide-page -->
how: The node moves the sun over the terrain for one day. At each step it finds the light on each slope and the shadows of the hills. Then it adds all steps.
effect latitude: A higher value is nearer to the north pole. In summer the days become longer, but the sun is lower and gives less light. A negative value is in the south, where day 172 is winter.
effect day: Changes the season. 172 is summer in the north and gives long days. 355 is winter: the days are short, and slopes that face north can get no sun.
effect samples: How many times the node looks at the sun. A low value gives large steps in the hours, and the light can be too high. A high value is more exact and takes more time.
effect shadows: On lets hills put shadows on other ground, so the valleys get fewer hours. Off is faster. Then only the direction and the slope of the ground count.
effect softness: A higher value makes softer edges between more and fewer hours. The change is small. You need Shadows on.
port height: The ground for the sun.
port mask: White gets much sun and dark gets little. It is almost never fully white, because the sun is not always above the ground.
port hours: The hours of direct sun on that day.
when: Use it to put plants on sunny slopes, or snow on slopes in the shade. Use it to compare summer and winter.
not: Do not use it for the light of one moment. Sun Shadow does that and is faster. Do not use it for clouds or temperature. Climate gives those.
similar datamaps.sun_shadow: Shows sun and shadow at one time of the day.
similar climate.climate: Gives rain, snow and temperature through the year.
look: Tops get many hours of sun. Deep valleys and steep slopes get fewer.
try day: 355
try latitude: 20
try shadows: false
<!-- /guide-page -->

## datamaps.sun_shadow
<!-- guide-page -->
how: The node puts the sun at one place in the sky. From each point it looks to the sun. When a hill is between them, the point is in the shadow.
effect sun_from: Direction uses Azimuth and Elevation. Time of day uses Latitude, Day of Year and Time. Then the node finds the place of the sun itself.
effect azimuth: Only when Sun From is Direction. Turns the sun around the map. 90 is east and 270 is west. The shadows fall to the other side.
effect elevation: Only when Sun From is Direction. A low sun makes long shadows. With 60 there was no shadow in the example. Below 0 all ground is dark.
effect latitude: Only when Sun From is Time of day. Moves the place to the north or the south. This changes the height and the direction of the sun.
effect day: Only when Sun From is Time of day. A winter day has a low sun and long shadows. A summer day has a high sun and few shadows.
effect hour: Only when Sun From is Time of day. 12 gives the shortest shadows. Early morning and evening give long shadows. At night all ground is dark.
effect softness: A higher value makes the edges of the shadows softer. 0 gives hard edges. The change is small.
port height: The ground that gets the light and makes the shadows.
port mask: White in the sun and black in the shadow of another hill. The edge is gray.
port light: The light on each slope. Slopes that face the sun are bright, and slopes that face away are dark. Shadows are black.
when: Use it to put the shadows of one time into a color map. Use it to see which valleys are dark in the evening.
not: Do not use it for the sun of a full day. Sun Exposure does that. Do not add it to a picture that already has light and shadows, for example from Camera View.
similar datamaps.sun_exposure: Adds the sun of a full day.
similar render.relief_shade: Makes the gray light of a printed map.
similar render.light_bake: Makes sun and sky light in color.
look: Long black shadows lie behind the mountains, on the side away from the sun.
try elevation: 5
try azimuth: 120
try sun_from: time
<!-- /guide-page -->

## datamaps.terrain_metrics
<!-- guide-page -->
how: The node compares each point with the ground around it. Mode selects what it measures. The result is a number for each point, not a new height.
effect mode: Position index shows tops as positive and valleys as negative. Ruggedness index shows how much the height changes near the point. Rugosity shows how much larger the real surface is than flat ground.
effect radius: The size of the area around each point. With Position index, a high value finds large mountains and valleys, and a low value finds small bumps. With Ruggedness index, a higher value gives higher numbers. With Rugosity, it gives numbers nearer to 1.
port height: The ground to measure.
port metric: The number for each point. The first two modes give metres. Rugosity gives 1 on flat ground and more on steep or rough ground. Connect it to Palette Map to see it.
when: Use it to find ridges and valleys of one size. Use it to find rough ground, for example for rock color.
not: Do not use it as a height. Do not use it when you need only the slope. Slope is easier.
similar datamaps.slope: Shows how steep the ground is.
similar datamaps.curvature: Shows hollows and ridges as masks.
similar datamaps.landform_classes: Gives each point a type, such as ridge or valley.
look: Tops and ridges are bright. Valleys are dark.
try radius: 2000
try mode: ruggedness_index
<!-- /guide-page -->

## datamaps.landform_classes
<!-- guide-page -->
how: Each point looks in eight directions. It sees if the ground there is higher, lower or level. This pattern gives one of ten types: Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope, Valley or Pit.
effect scale: A higher value first makes the ground smoother. Small ridges, valleys and pits disappear, and more ground becomes Slope. With 0 you get many small areas.
effect radius: How far each point looks. A higher value finds more ground as ridge and valley, and less as Slope. A low value finds only small and near shapes.
effect flatness: A higher value counts gentle ground as level. Then more ground becomes Flat, Shoulder and Footslope. With 15 most ground in the example was Flat.
port height: The ground to look at.
port class: The number of the type, from 1 for Flat to 10 for Pit. Connect it to Palette Map to see all types.
port masks: One mask for each type, for example user.ridge and user.valley. Connect it to Mask Split and write the name in Key.
when: Use it to treat ridges, slopes and valleys in different ways. For example, put rock on ridges and soil in hollows.
not: Do not use it when you need only one type. Feature Select or Curvature is easier. Do not use the class number as a height or as a mask.
similar datamaps.terrain_metrics: Gives a number for high and low ground, not a type.
similar datamaps.feature_select: Finds one kind of shape as a mask.
similar datamaps.map_clusters: Makes groups from two or three maps, without names.
look: Each gray level is one type. The ridges and the valleys are thin lines.
try flatness: 5
try radius: 300
<!-- /guide-page -->

## datamaps.map_clusters
<!-- guide-page -->
how: The node reads two or three maps at each point. Points with almost the same values go into one group. The node finds the groups itself. Group 1 has the lowest values of Map A.
effect clusters: How many groups the node makes. A low value gives a few large areas. A high value divides the terrain into more parts.
effect seed: Starts the search in another way. With few groups you see almost no change. With 8 groups many borders and group numbers can change.
effect sim_res: How many points the node uses to find the groups. A low value is faster, but the borders move. The final edges are always sharp. 0 uses the setting of the build.
port a: The first map, for example a height. It also sets the order of the group numbers.
port b: The second map, for example the slope.
port c: A third map, for example the hours of sun. You do not need it.
port class: The number of the group, from 1 up. Connect it to Palette Map to see the groups.
port masks: One mask for each group, with the names user.cluster_1, user.cluster_2 and so on. Mask Split can take one out.
when: Use it to divide the terrain into areas that belong together. For example, find low and wet, or high and sunny ground.
not: Do not use it when you know the limits. Band Select is easier. Do not use a rough map, because the groups then get many small spots. Make the map smooth first.
similar datamaps.landform_classes: Has ten fixed types with names.
similar color.lookup_map: Colors the terrain from two maps without groups.
similar basic.band_select: Selects one area with limits that you set.
look: Each gray level is one group. Ground of the same kind has the same level at many places.
try clusters: 8
<!-- /guide-page -->

## datamaps.direction_hue
<!-- guide-page -->
how: The node gives each direction its own color. It reads the direction from the wire on Direction. Without this wire, it uses the way down the slope of Height.
effect full: The length that gets the full color. A higher value makes the picture paler. A lower value gives stronger colors on gentle slopes. When Fade Short is off, it changes nothing.
effect fade: On makes short directions and gentle slopes pale. Off shows each direction in full color, so you also see gentle ground.
port vector: A map of directions, for example Flow direction of Hydraulic Erosion.
port height: The ground. The node uses it only when Direction has no wire. Then the color shows the way down the slope.
port color: The directions as colors. Use it to look at data.
when: Use it to see where the water of an erosion node flows. Use it to see which slopes face the same way.
not: Do not use it as the final color of a terrain. The colors have no meaning for rock or plants. Do not leave the two inputs open, because the picture is then gray.
similar datamaps.slope: Shows how steep the ground is, but not the direction.
similar datamaps.sun_exposure: Shows which slopes get much sun.
look: All slopes that go the same way have the same color.
try fade: false
<!-- /guide-page -->

# 12. Color

## color.palette_map
<!-- guide-page -->
how: Gradient mode gives each value one color from a row of colors, from low to high. Natural mode looks at the height and the slope. It paints sand, plants, soil, loose stones, rock and snow where they fit. Below, "the range" goes from the lowest value to the highest value that Range sets.
effect mode: Gradient shows one row of colors from low to high. A new node goes from black to white. Natural mode paints the ground: sand low, plants above it, then soil and snow, and rock on steep ground.
effect palette: Gives other colors to all of the terrain. Gradient mode uses the row of colors of the palette. Natural mode uses its rock, plant, sand and snow colors. With None, Gradient mode uses Colors.
effect colors: Only when Mode is Gradient and Palette is None. The left color goes on the lowest values, the right color on the highest values.
effect reverse: Only when Mode is Gradient. On turns the row of colors around. Low ground then gets the color of high ground.
effect range: Auto uses the lowest and highest value of this terrain, so all colors show. World heights uses the height range of the world. A low terrain then shows only the low colors. Manual uses Low and High.
effect low: Only when Range is Manual. All ground below this value gets the lowest color. A higher value makes more ground sand in Natural mode.
effect high: Only when Range is Manual. A higher value moves the colors up. The top of a low mountain then loses its snow. A lower value gives more snow.
effect snow_line: Only when Mode is Natural mode. A lower value brings the snow farther down. A value near 1 leaves almost no snow.
effect tree_line: Only when Mode is Natural mode. A lower value makes the green belt smaller and shows more brown soil. A higher value takes the green up to the snow.
effect beach: Only when Mode is Natural mode. A higher value makes the low sand area larger. With 0 there is almost no sand.
effect rock_slope: Only when Mode is Natural mode. A lower value shows gray rock also on gentle ground, and the plants go away. A high value hides the rock.
effect stream: Only when Mode is Natural mode and Flow has a wire. A higher value draws more and stronger stream lines. With 0 there are no stream lines.
effect softness: Only when Mode is Natural mode. With 0 the colors have sharp borders. A high value mixes them softly, and a little snow color reaches lower ground.
effect ramp: Only when Mode is Natural mode. A higher value makes low ground darker and high ground lighter. The snow does not change.
port value: The numbers that become colors. This is usually the final height. A mask or a slope also works in Gradient mode.
port flow: White where water runs. Natural mode paints stream lines there. Connect Flow of Hydraulic Erosion.
port color: One color for each point. The height does not change.
when: Use it as the first color node after the height is ready. Use Natural mode for real ground. Use Gradient for a height map or to show any other value.
not: Do not use it when two values must decide the color. Lookup Map does that. Do not use Natural mode on a mask, because it needs a real height for the slopes.
similar color.lookup_map: Uses two values, for example the height and the slope.
similar color.photo_gradient: Also uses one row of colors, but takes it from a picture.
similar life.plant_cover: Its colors come from a climate and from plants.
look: Low ground is the color of sand or plants. The steep ground is gray and the tops are white.
try snow_line: 0.4
try rock_slope: 30
<!-- /guide-page -->

## weather.mineral_staining
<!-- guide-page -->
how: Minerals come out of the rock at some places on steep ground. From each place, a colored line runs down the slope and becomes weaker. Hollows without a way out get white salt: rings at the edge and a crust on the floor.
effect preset: Selects the color of the lines. Iron is rust brown, Manganese is dark, Copper is green and Carbonate is pale. Custom uses Stain color. The lines stay at the same places.
effect stain_color: Only when Mineral is Custom. Gives the lines this color.
effect amount: A higher value makes the lines cover the ground color more. With 0 you see no lines. The Stain mask does not change.
effect streak_length: A higher value makes the lines longer and stronger at their end. A low value gives short, weak lines. Above 1,000 m the change is small.
effect streak_spacing: A low value gives many thin lines close together. A high value gives a few wide lines.
effect coverage: A higher value makes more places give minerals, so you see more lines. With 0 there are none.
effect patch_size: A low value spreads the lines over all steep ground. A high value puts them in a few groups, with clean rock between them.
effect source_slope: A lower value lets lines start also on gentle ground. A high value leaves lines only on the steepest walls. On soft hills it then removes all lines.
effect seed: Puts the lines at other places. A higher value is not better.
effect base_color: Only when Color has no wire. The color of all ground below the lines and the salt.
effect salt: A higher value makes the salt whiter. With 0 there is no salt.
effect salt_color: The color of the rings and of the crust.
effect ring_spacing: A low value puts the rings close together, and the hollow becomes one white area. A high value gives wide rings and a smaller crust.
effect rings: More rings show more of the old shore and leave a smaller white crust. With 1 almost all of the hollow is white.
effect min_depth: A higher value keeps salt only in the deep hollows.
effect min_size: A higher value removes the salt from the small hollows. Use it when you see too many white spots.
effect crust_slope: A higher value lets the crust also cover floors that are not flat. The change is small.
effect guide: Only when the view or the build is finer than Simulation resolution. A low value makes the lines follow the small shapes of the ground, with rough edges. A high value makes them soft.
effect sim_res: The size of the grid that finds the lines and the hollows. A higher value gives thinner lines and other small hollows, and takes more time. 0 uses the setting of the build.
port height: The ground. Its steep parts give the lines and its hollows give the salt.
port color: The color map that gets the lines. Usually this is Color of Palette Map.
port source: Lines start only where this mask is white. Without a wire they can start on all steep ground. It does not change the salt.
port fx.mask: Shows the new colors only where the mask is white. The Stain and Salt outputs do not change.
port color: The color map with the mineral lines and the salt.
port stain: White where the lines are. It becomes darker toward the end of each line.
port salt: White where salt lies.
when: Use it on rock walls, canyons and dry land. Put it after Palette Map and before the water.
not: Do not use it on soft hills, because there is no steep ground for the lines. Set Salt to 0 when lakes fill the hollows.
similar weather.pigment_transport: Moves the colors that are there. It does not add a new color.
similar color.color_layers: Adds a color where a mask is white, but it draws no lines.
look: Thin colored lines go down the steep walls. Some hollows are white.
try preset: copper
try coverage: 1
try salt: 0
<!-- /guide-page -->

## weather.pigment_transport
<!-- guide-page -->
how: Water takes some color from the ground where it wears the ground away. It takes this color down the slope. It puts it down on flat ground, in lakes and along the streams.
effect pickup: A higher value moves more color down. The valleys then take the color of the high ground. With 0 nothing moves.
effect travel: A low value puts the color down near its start, so each small slope gets a thin trail. A high value takes it to the valleys and lakes. With a very high value, more color leaves the map.
effect settle_slope: Only when Wear or Deposit has no wire. A higher value moves less color, because less ground counts as steep. A low value gives stronger trails and lakes.
effect flow_spread: Adaptive keeps the trails thin on steep ground and wide on flat ground. Fixed uses the same width everywhere. The difference is small.
effect focus: Only when Flow spread is Fixed. A higher value makes the trails a little thinner. A lower value makes them wider.
effect strength: A lower value shows less of the moved color. With 0 the input color stays as it is. The Pigment mask does not change.
effect guide: Only when the view or the build is finer than Simulation resolution. A low value gives the trails sharp edges. A high value makes them soft and wide.
effect sim_res: The size of the grid for the water. A low value gives wide, coarse trails. A higher value gives thin trails and takes more time. 0 uses the setting of the build.
port color: The color map before the water moves it. It can also be an imported picture.
port height: The ground that leads the water down.
port wear: White where the water wears the ground away. Connect Wear of Hydraulic Erosion. Without it, steep ground gives the color.
port deposit: White where the water puts material down. Connect Deposit of Hydraulic Erosion. Without it, flat ground takes the color.
port fx.mask: Shows the moved color only where the mask is white. The Pigment output does not change.
port color: The color map with the moved color.
port pigment: White where much of the color came from higher ground.
when: Use it after erosion and after the first color node. Use it to join the rock color and the valley color in a natural way.
not: Do not use it when all ground has the same color, because you then see no change. Do not put it after Water Tint, because it then also moves the water color.
similar weather.mineral_staining: Adds a new color in thin lines.
similar color.color_layers: Puts a color where a mask is white. It does not follow the water.
look: The low ground takes some color of the rock above it. The Pigment output shows the trails best.
try pickup: 1
try travel: 100
<!-- /guide-page -->

## color.lookup_map
<!-- guide-page -->
how: The node has a square table of colors. The value of X selects the place from left to right. The value of Y selects the place from bottom to top. Each point of the ground gets the color at that place.
effect source: Two gradients makes the table from Bottom Colors and Top Colors. Image file uses a picture as the table. Without a file, the node shows a notice and uses the two gradients.
effect bottom: Only when Lookup is Two gradients. The colors where Y is low. The left color is for low X, the right color for high X.
effect top: Only when Lookup is Two gradients. The colors where Y is high. Between the two rows, the colors mix. Without a wire on Y you do not see them.
effect file: Only when Lookup is Image file. Selects the picture. Its left side is low X and its bottom is low Y.
effect x_range: Auto uses the lowest and highest X of this terrain. World heights uses the height range of the world. Manual uses X Low and X High.
effect x_low: Only when X Range is Manual. All X values below it get the left color. A higher value makes more ground the left color.
effect x_high: Only when X Range is Manual. A lower value makes the right color start lower. A higher value keeps most ground near the left color.
effect y_range: Auto uses the lowest and highest Y. Use Manual when Y is a slope or a mask. World heights is for a height. With a slope it shows almost only Bottom Colors.
effect y_low: Only when Y Range is Manual. All Y values below it get Bottom Colors. A higher value keeps more ground in Bottom Colors.
effect y_high: Only when Y Range is Manual. A lower value gives Top Colors to more ground. When it is too low, all ground gets Top Colors.
port x: The first value. Usually this is the height.
port y: The second value, for example Slope or Wetness. Without a wire, all ground gets Bottom Colors.
port color: One color for each point.
when: Use it when the color must change with two values. For example, show high ground and steep ground in different colors.
not: Do not use it when only the height decides the color. Palette Map is simpler. Do not use it to put a color in a drawn area. Color Layers does that.
similar color.palette_map: Uses one value. Its Natural mode also reads the slope of the height.
similar color.color_layers: Mixes full color maps with masks.
look: Dry ground is light brown and wet ground is green. High ground is grayer than low ground.
try x_high: 800
try y_range: world
<!-- /guide-page -->

## color.photo_gradient
<!-- guide-page -->
how: The node finds the main colors of a picture. It puts them in a row from dark to light. Low ground gets the dark colors and high ground gets the light colors. The place of a color in the picture does not matter.
effect file: Selects the picture. A wire on Image is used instead of the file. With no picture, the ground goes from black to white and the node shows a notice.
effect method: Clusters finds the colors that the picture uses most. Lightness steps takes the mean color of each step from dark to light. It mixes different colors with the same brightness. With many colors, the two look almost the same.
effect count: With 2 the ground has one soft change from dark to light. A higher value shows more bands of different colors.
effect seed: Only when Method is Clusters. Starts the search again and can find slightly different colors. Some values change almost nothing. A higher value is not better.
effect range: Auto shows all colors on this terrain. World heights uses the height range of the world, so a low terrain shows mainly the dark colors. Manual uses Low and High.
effect low: Only when Range is Manual. All ground below this value gets the darkest color. A higher value makes the dark area larger.
effect high: Only when Range is Manual. A lower value brings the light colors farther down. A higher value makes most of the terrain dark.
port value: The numbers that become colors. Usually this is the final height.
port image: A color map as the picture. It is used instead of the file.
port color: One color for each point.
when: Use it when you have a photo with the colors that you want. A photo with a few clear colors works best.
not: Do not use it to put the photo itself on the ground. The Color output of Import does that. Do not use it when each color needs its own height. Palette Map does that.
similar color.palette_map: Uses colors that you select, and can read the slope.
similar color.lookup_map: Uses a picture as a table for two values.
look: The low ground has the dark plant colors. The high ground has the light ones.
try count: 2
<!-- /guide-page -->

## color.color_layers
<!-- guide-page -->
how: The node starts with the color from Base. Then it puts the layers on it, one after the other. A layer shows only where its mask is white. Only the first 16 layers are used.
effect layers: The list has one entry for each wire. Blend: Normal covers the color below. Multiply and Darken make it darker. Screen, Add and Lighten make it lighter. Overlay and Soft Light change the ground color less than Normal. Subtract with a light layer gives black. Difference gives colors that are not natural. Opacity: a lower value lets the color below show through. Visible off hides the layer. Solo hides all layers without Solo, but the Base stays.
port base: The color below all layers. Without a wire, the ground without a layer is transparent and can look black.
port layers: The extra colors. The first wire is the bottom layer. This input takes many wires.
port layer_masks: One mask for each layer, in the same order. White shows the layer. A layer without a mask covers all of the ground. This input takes many wires.
port fx.mask: Shows the layers only where the mask is white. In the black areas you see the Base.
port color: The Base with all layers on it.
when: Use it to add snow, sand, plants or rock to a color map. Use it to join two or more color nodes.
not: Do not use it to color water. Water Tint makes deep water darker. Do not use it for heights. Layer Stack does that.
similar color.water_tint: Puts only water on a color map, and uses the depth.
similar compose.layer_stack: Does the same for heights.
similar weather.pigment_transport: Mixes the colors along the water, without a mask.
look: Plant colors cover the ground where plants grow. The rock keeps its rust-colored lines.
<!-- /guide-page -->

## color.water_tint
<!-- guide-page -->
how: The node looks at the depth of the water. In shallow water you still see the ground. Deep water shows only the color of the water. Dry ground does not change.
effect river: The color of the rivers. Tropical is blue-green, Glacial milk is light gray-blue, Murky is green-brown and Peat brown is dark brown. In a far view, rivers are thin and you see only a small change.
effect lake: The color of the lakes, with the same nine choices. Alpine is dark blue-green.
effect sea: The color of the sea. Deep ocean is dark blue, Tropical is blue-green and Bright Lake is strong light blue. Night Sea shows more of the sea floor and then becomes almost black.
effect water_type: Only when Water Type has no wire. All water then gets the color of this kind.
effect clarity: A higher value lets you see the ground through deeper water. You see it at the shore and in rivers. Deep water changes little. Below 1 the change is very small.
effect turbidity: A higher value makes all water brown, as after much rain. With 0 the water has a clean, dark color.
effect shore: Makes the water light where it is less deep than this value. A higher value gives a wider light band along the shore. With 0 there is no band. The normal value is hard to see on a large map.
effect foam: A higher value makes the shore band whiter. With 0 there is no band. It needs a Shore Band above 0.
port color: The color map of the land.
port water_depth: The depth of the water, in metres. Connect Water depth of Water Bodies. Do not connect Water surface.
port water_type: Which kind of water is at each point. Connect Water type of Water Bodies. Without a wire, the sea, lakes and rivers all have the same color.
port fx.mask: Colors only the water in the white areas of the mask. The other water keeps the ground color.
port color: The color map with the water on it.
when: Use it as the last color node, so that the water is on top of all ground colors.
not: Do not use it when there is no water depth. Do not add it before Map Sheet, because the map draws its own water.
similar color.color_layers: Puts any color on a mask, but does not know the depth.
similar water.water_bodies: Makes the water and its depth. It gives no color.
look: The sea is dark blue. Shallow water is lighter than deep water.
try sea: tropical
try turbidity: 0.5
try shore: 20
<!-- /guide-page -->

# 13. Maps, light and files

## carto.map_sheet
<!-- guide-page -->
how: The node draws a map from the height. It adds colors, shaded slopes, height lines, numbers, a scale bar and a north arrow. The button Export SVG writes the lines as a vector file.
effect style: Topographic has soft land colors and brown lines. Hypsometric has strong green and orange colors. Ink is black on white. Nautical shows the sea depth and has plain land. Blueprint has white lines on blue.
effect interval: The height step between two lines. A lower value draws more lines, and steep ground becomes dark. A higher value gives a clean map with a few lines.
effect index_every: Every line with this number is thick and can have a number. A lower value gives more thick lines. With 0 there are no thick lines and no numbers.
effect contours: Off removes the height lines and their numbers. The colors and the shading stay.
effect line_width: A higher value makes the lines wider. In a small picture, values below 1 look the same, because a line cannot be thinner than 0.6 pixels.
effect hillshade: A higher value makes the slopes darker on the side away from the light. With 0 the map is flat and light.
effect exaggeration: A higher value makes the shading stronger, also on gentle ground. The heights do not change. With Hillshade 0 it does nothing.
effect light_azimuth: Changes the side that the light comes from. 315 is the usual north-west. With light from the south, valleys can look like ridges.
effect sea: On colors all ground below sea level blue and draws the coast. Off shows it as land. Without ground below sea level, nothing changes.
effect labels: Off removes the numbers on the thick lines. The lines then have no gaps.
effect label_size: A higher value makes the numbers larger. The scale bar and the north arrow also grow.
effect label_spacing: A lower value writes more numbers on the map. A higher value writes fewer.
effect grid: On draws thin straight lines over the map.
effect grid_spacing: You see it only when Grid is on. A higher value gives fewer grid lines. With 0 the node selects a round distance.
effect scale_bar: Off removes the bar in the lower left corner.
effect north_arrow: Off removes the arrow in the upper right corner.
effect svg_size: Only for Export SVG. Sets the longer side of the drawing, in pixels. A small value also makes a smaller file. The picture in the app does not change.
effect simplify: Only for Export SVG. A higher value gives simpler lines and a much smaller file. With 0 the file is about ten times larger. The picture in the app does not change.
port height: The ground for the map. Use the final height.
port tint: The input Colour. Your colors replace the colors of the style. Shading and lines go on top. A dark color map makes the lines hard to see.
port water: White where rivers and lakes are. The map colors them blue and draws a line around them. Connect Water of Water Bodies.
port color: The finished map.
when: Use it for a map to print or to look at. Use Export SVG when you want to edit the lines in a drawing program.
not: Do not put its color on a 3D surface, because the lines and numbers are part of the picture. Do not use it when you want only the lines. Value Lines does that.
similar carto.value_lines: Draws only lines, as a mask for your own colors.
similar render.relief_shade: Adds only the shading to your own colors.
look: Lines go around the mountains. Lines that are close together show steep ground.
try style: ink
try interval: 200
try hillshade: 1
<!-- /guide-page -->

## carto.value_lines
<!-- guide-page -->
how: With Source Value, the node draws a line where the value is the same, as on a hiking map. With Mask edge, it draws lines around the edge of a white area. The result is a mask: white lines on black.
effect source: Value draws height lines over all of the ground. Mask edge draws a coast or an outline. Without a mask, Mask edge uses the Value input and Edge Level.
effect side: Only when Source is Mask edge. Outside draws lines only in the black area, Inside only in the white area. Both draws them on the two sides.
effect interval: The step between two lines. For a height, it is in metres. A lower value gives more lines. With Mask edge it is a distance in pixels, and a higher value gives a wider group of lines.
effect first: Moves the lines. For a height, 25 with a step of 50 puts the lines at 25 m, 75 m and so on. With Mask edge, a higher value moves the first line away from the edge.
effect count: With Value, 0 draws lines at all heights. Another number draws only that many lines, from First up. With Mask edge, 0 and 1 draw one line. More than 16 has no effect.
effect width: A higher value makes the lines wider. In a small picture, values below 1 look the same.
effect softness: A higher value makes the sides of the lines soft and the lines wider. With Mask edge it gives a glow along the coast.
effect edge_level: Only when Source is Mask edge. It works only when Mask has no wire. Lines go around the area where the value is at or above this number.
effect fade: Makes each next line weaker. With 1 the last line is not visible. It works only when Count is more than 1.
port value: The value for the lines, for example the final height.
port mask: With Mask edge, the lines go around the white area. With Value, lines show only in the white area. This input takes many wires.
port lines: White on the lines and black between them.
when: Use it to draw height lines on your own color map. Use it for a coast line with ripple lines in the sea.
not: Do not use it when you want a finished map. Map Sheet also draws numbers and a scale.
similar carto.map_sheet: Draws a full map with the same kind of lines.
similar basic.band_select: Makes one white band between two heights, not thin lines.
look: White lines follow the same height around the mountains. Connect them to a layer mask of Color Layers to give them a color.
try source: mask_edge
try interval: 200
try width: 3
<!-- /guide-page -->

## render.relief_shade
<!-- guide-page -->
how: The node looks at the direction of each slope. Slopes toward the light become lighter and slopes away from it become darker. Flat ground keeps its color. No mountain throws a shadow on other ground.
effect light_azimuth: Changes the side that the light comes from. 315 is north-west, as on most maps. With light from the south-east, valleys can look like ridges.
effect light_elevation: A low light gives strong contrast with large dark areas. With 90 the light comes from above, and all slopes become a little darker.
effect lights: Three adds two weaker lights from the sides. The dark sides become lighter, and you see more shape in them. The change is small.
effect exaggeration: A higher value makes the shading stronger, as if the slopes were steeper. The height does not change. With 0 you see no shading.
effect strength: A lower value keeps more of the input color. With 0 the color does not change. The Shade mask does not change.
effect ambient: A higher value makes the dark sides lighter. With 0 the darkest sides become black.
effect highlight: A higher value makes the slopes toward the light lighter. With 0 they keep the color of flat ground. The Shade mask does not change.
effect occlusion_strength: It works only when Occlusion has a wire. A higher value makes the hollows and valleys darker.
effect shadow_color: Gives the shadows a color. Brown makes them warmer and a little lighter. White removes almost all of the shadow.
port height: The ground that gives the shading. Use the final height.
port color: The color map to shade. Without a wire you see gray ground.
port occlusion: Dark in the hollows and white on open ground. Connect the output of the Occlusion node.
port fx.mask: Shades only the white areas of the mask. Use a land mask to keep the sea flat.
port color: The color map with the shading.
port shade: The shading as a mask. White is flat ground or ground toward the light. Dark is ground away from the light.
when: Use it at the end of a map or a color picture, to show the shape of the ground. It is fast.
not: Do not use it when you want real shadows. Light Bake does that. Do not use it before a program that adds its own light.
similar render.light_bake: Interchangeable for a picture from above. It adds real shadows and sky light, and is slower.
similar carto.map_sheet: Has its own shading. You do not need the two together.
look: The slopes on the south-east side are darker than those on the north-west side.
try exaggeration: 4
try light_azimuth: 135
try light_elevation: 20
<!-- /guide-page -->

## render.light_bake
<!-- guide-page -->
how: The node puts the light of the sun and the sky on the colors. Mountains throw shadows on other ground. Slopes also send some light to each other. Combined is the sum of all this light.
effect sun_from: Direction uses Azimuth and Elevation. Time of Day finds the sun from Latitude, Day of Year and Time.
effect azimuth: Only when Sun From is Direction. Changes the side that the sun comes from. 90 is east, 180 is south and 300 is north-west.
effect elevation: Only when Sun From is Direction. A low sun gives long shadows, warm light and a dark picture. A high sun gives a bright picture with almost no shadows. Below 0 the picture is black.
effect latitude: Only when Sun From is Time of Day. Moves the place on the earth. In June, a place in the south has a low sun and long shadows.
effect day: Only when Sun From is Time of Day. In the north, a winter day such as 355 gives a low sun, long shadows and a dark picture.
effect hour: Only when Sun From is Time of Day. The light is brightest at 12. In the morning it comes from the east and in the evening from the west. At night the picture is black.
effect softness: A higher value makes the edges of the shadows softer. You see it best with a low sun and steep ground. With a high sun there is almost no change.
effect radius: A higher value makes wide valleys a little darker. You see it best in the Occlusion output. In Combined the change is very small.
effect bounces: Off removes the light that slopes send to each other, so shadows become a little darker. Two is almost the same as One and takes more time.
effect bounce_radius: Only when Bounces is not Off. A low value makes the light between slopes weaker. The change is very small.
effect brightness: Makes all light stronger or weaker. 2 gives twice as much light. The Shadow, Occlusion and Normal outputs do not change.
port height: The ground that makes the shadows. Use the final height.
port color: The colors that get the light. Without a wire the ground is gray.
port combined: The colors with all light and shadows. This is the usual output.
port direct: Only the light of the sun. The shadows are black.
port sky: Only the blue light of the sky. It is dark.
port bounce: Only the light that slopes send to each other. It is very dark.
port shadow: White in the sun and black in the shadow.
port ao: White on open ground and dark in deep valleys. Connect it to Occlusion of Relief Shade.
port normal: The direction of the ground as a color. Flat ground is light blue.
when: Use it to make a picture from above with sun and shadows. Use Shadow and Occlusion as masks for color.
not: Do not use Combined in a program that adds its own light, because you then see the shadows twice. Do not use it only for a map. Relief Shade is faster.
similar render.relief_shade: Interchangeable for a map. It is much faster, but it has no real shadows.
similar render.camera_view: Uses the same light, but makes a picture from a camera.
similar datamaps.sun_shadow: Gives only the shadow as a mask.
look: The sides toward the sun are bright. Dark shadows lie behind the steep mountains.
try elevation: 15
try azimuth: 120
try brightness: 2
<!-- /guide-page -->

## render.camera_view
<!-- guide-page -->
how: The node is a camera. In the graph it passes the height and the color on and changes nothing. You see the settings only in the picture that the button Render writes.
effect camera_from: Orbit uses the settings below. 3D View uses the camera of the 3D view when you render in the app. The command line always uses Orbit.
effect projection: Perspective looks like a photo: far ground is smaller. Orthographic shows near and far ground at the same size, as a model from above.
effect view_azimuth: Only when Camera From is Orbit. The side where the camera stands. 0 is north of the terrain, 90 is east and 180 is south.
effect view_elevation: Only when Camera From is Orbit. A low value looks along the ground and shows the sky. 90 looks straight down.
effect distance: Only when Camera From is Orbit. A lower value makes the terrain larger in the picture. A high value makes it small.
effect target_x: Only when Camera From is Orbit. Moves the point where the camera looks. 0 is the west edge and 1 is the east edge.
effect target_y: Only when Camera From is Orbit. Moves the point where the camera looks. 0 is the south edge and 1 is the north edge.
effect fov: Only when Projection is Perspective. A low value shows a small part and makes it large. A high value shows more sky and makes the terrain small.
effect sun_from: Direction uses Azimuth and Elevation. Time of Day finds the sun from Latitude, Day of Year and Time.
effect azimuth: Only when Sun From is Direction. Changes the side that the sun comes from, and which slopes are dark.
effect elevation: Only when Sun From is Direction. A low sun gives a dark picture with an orange sky. A high sun gives bright, clear colors.
effect latitude: Only when Sun From is Time of Day. Moves the place on the earth, so the sun is higher or lower.
effect day: Only when Sun From is Time of Day. A winter day in the north gives a low sun and warm, dark light.
effect hour: Only when Sun From is Time of Day. The sun is highest at 12. Early and late hours give light from the side.
effect softness: A higher value makes the edges of the shadows softer. You see it only with a low sun and steep mountains.
effect radius: A low value makes deep valleys a little lighter. On gentle ground you see no change.
effect bounces: Off makes the shadows in steep valleys a little darker. Two is almost the same as One. On gentle ground you see no change.
effect bounce_radius: Only when Bounces is not Off. How far the light goes between slopes. The change is very small.
effect haze: A higher value makes the ground blue and pale. A value of 8 makes a small terrain look large. A very high value hides it. With 0 the colors are clear and dark.
effect fog: A higher value makes the fog thicker, first on the low ground and in the background. With 0 there is no fog.
effect fog_height: Only when Fog is more than 0. A higher value lifts the fog, and then only the tops are clear.
effect fog_thickness: Only when Fog is more than 0. A low value keeps the fog in a flat layer on the low ground. A high value hides also the tops.
effect light_shafts: Only when Fog is more than 0. On lets mountains throw shadows into the fog. You see it only with a low sun and high mountains. It takes more time.
effect width: The width of the picture in pixels. A wide picture shows more ground on the left and right.
effect height: The height of the picture in pixels. A higher picture shows the terrain larger, and cuts it at the sides when it is narrow.
effect samples: More rays make the edges smoother and take more time. You see it only on the outline of the ground.
effect exposure: A higher value makes the PNG picture brighter, and a lower value makes it darker. The EXR file does not change.
effect passes: Beauty Only writes one picture. All Passes also writes the light, the shadow, the depth and other parts as their own files.
effect format: Selects the file types: PNG, EXR or the two together. Use PNG to look at the picture. Use EXR for exact values.
port height: The ground in the picture. Use the final height.
port color: The color of the ground. Without a wire the ground is gray.
port water: The depth of the water, in metres. Connect Water depth of Water Bodies. Water surface is not correct, because the camera then puts water on the land.
port points: Plants or rocks. They do not show in the main picture. All Passes writes them as a separate picture.
port height: The same height as the input.
port color: The same color as the input.
when: Use it for a picture of the finished terrain from the side.
not: Do not use it to change the terrain. Do not give it colors from Light Bake, because the camera adds its own light.
similar render.light_bake: Makes a picture straight from above, for use in the graph.
similar render.relief_shade: Adds a simple shading for a map.
look: The preview shows only the color. Click Render to see the picture from the camera.
try view_azimuth: 90
try distance: 0.6
try haze: 8
<!-- /guide-page -->

## basic.switch
<!-- guide-page -->
how: The node lets one input through and stops the others. It does not change the height. Only the selected input is calculated, so the others take no time.
effect index: 1 shows A and 2 shows B. 3 shows the first wire of More, 4 the second, and so on. Above the last wire, you see the last wire and a notice. An index for A or B without a wire stops the node with an error.
port a: The first ground. This input needs a wire.
port b: The second ground.
port more: More grounds, in the order of their wires. This input takes many wires.
port height: The selected ground.
when: Use it to compare two or more versions of a terrain with one click. Put it before the color nodes, so that the colors also change.
not: Do not use it to mix two grounds. Mask Blend and Layer Stack do that. It takes only heights, not colors or masks.
similar basic.mask_blend: Shows two grounds at the same time, each in its own area.
similar compose.layer_stack: Puts all grounds together.
look: You see one of the grounds, with no change.
try index: 2
try index: 13
<!-- /guide-page -->

## basic.output
<!-- guide-page -->
how: Output marks a result for the build. It does not change the graph. Build writes a file, or a set of files, for each Output. The size of the picture comes from the build.
effect port: Selects the input that goes into the file. One Output writes one kind of data, so use two Outputs for a height and a color. Without a wire on that input, the file is empty.
effect name: Gives the file its name. With no name, the file is called terrain. Two Outputs with the same name write to the same file, and only one result stays.
effect format: Changes the type of the file. PNG is good for pictures. OpenEXR keeps exact values and needs a float Depth. OBJ, PLY mesh and GLB make a 3D surface. GLB also needs Layout Adaptive mesh. WebP is only for masks and colors. CSV and PLY points are only for points.
effect depth: How many gray steps the file can hold. A height in 8-bit has visible steps. 16-bit is smooth. A 32-bit TIFF or OpenEXR holds the real metres. Use 8-bit for colors.
effect layout: Single file writes one file. Tiles cuts the picture into squares. Splat RGBA writes the Layers masks. Normal map writes the direction of the slopes. Adaptive mesh and USD scene write a 3D surface. Tempestarium writes a height file and settings for that program.
effect tile_size: Only when Layout is Tiles. A smaller value gives more files. A tile as large as the picture gives one file.
effect shared_edge: Only when Layout is Tiles. On repeats the edge of each tile in the next tile, so a game engine shows no gaps. Use it with a size such as 129 or 1025.
effect y_up: Only when Layout is Tiles. On starts the row numbers in the south. The pictures stay the same, and only their names change.
effect naming: Changes the pattern of the file name. Write {name} for the name. Tiles need {x} and {y}, or {row} and {col}. Without them the build stops when there is more than one tile.
effect normalization: Only when Write is Height. World height range gives the same gray for the same height in all builds. Measured range uses all grays from black to white, so small heights show better.
effect skirt: Only when Format is OBJ mesh or PLY mesh. On adds walls at the edge, so that the mesh looks solid. It does nothing when Mask has a wire.
effect splat_preset: Only when Layout is Splat RGBA. Unity and Godot put four masks into one picture, and only the file name differs. Unreal writes one gray picture for each mask.
effect normal_convention: Only when Layout is Normal map. DirectX turns the green part around. With the wrong choice, bumps look like holes. Use DirectX for Unreal and OpenGL for Blender, Unity and Godot.
effect normal_strength: Only when Layout is Normal map. A higher value makes the slopes look steeper. With 0 the map is flat.
effect mesh_error: Only when Layout is Adaptive mesh or USD scene. A higher value gives far fewer triangles and a smaller file, but small shapes go away.
effect mesh_triangles: Only when Layout is Adaptive mesh or USD scene. The mesh stops at this number of triangles. A low value makes the ground coarse.
effect usd_up_axis: Only when Layout is USD scene. Selects the axis that points up. With the wrong choice, the terrain lies on its side in the other program.
port height: The height to write. The mesh and Normal map layouts also use it.
port mask: The mask to write. With OBJ or PLY mesh, only the ground in the white area goes into the file.
port color: The color to write. With Adaptive mesh and USD scene, it is the picture on the surface.
port points: Plants or rocks to write. Set Format to CSV points or PLY points.
port layers: The masks for a splat map, one for each material. Only Splat RGBA uses them. This input takes many wires.
port curves: Roads and rivers as lines. Only USD scene uses them. This input takes many wires.
port height: The same height as the input.
port mask: The same mask as the input.
port color: The same color as the input.
port points: The same points as the input.
when: Use one for each file that you want. Put it at the end of the graph.
not: Do not use it to look at a result. The view shows every node without it. Do not use it for the picture of Camera View, because its button Render writes that.
similar render.camera_view: Writes a picture from the side with its button Render.
look: The height does not change here. After a build, you find the file in the build folder.
try format: tiff
try depth: u8
try layout: tiles
<!-- /guide-page -->
