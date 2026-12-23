# The effects place

`fixtures/places/09-effects/Effects.rbxlx` is the Baseplate, wider and at 20:00, with the main properties of `ParticleEmitter`, `Beam`, `Trail`, `Fire`, `Smoke`, `Sparkles`, `Explosion` and the three lights shown one at a time, and seven scenes that put them together. `placewright.toml` beside it names the place, and `assets/` holds its images, all our own. [Effects](design/effects.md) is how they are drawn. There is no record of what Studio shows yet; [what to compare](#what-to-compare-with-studio) lists what one should settle.

## The rows

Each row is a Folder in Workspace, a line of stations along X with a wall behind it, seen from +Z. A station is a Folder in the row, with its name and what it sets on a label. Within a row, a station differs from `Base` in what its label says; `ClassDefault` sets nothing but what the class cannot do without. In `Legacy`, `Lights` and `Explosions` the first station of each class is the default.

The keys 1 to 9 and 0 put the character in front of a row, and pressed again at its next part. N makes it night and M day; both set Workspace's attribute `EffectsTime`, the hour, which any script may set.

P steps through the post effects and the clouds, one at a time over whatever is in view, and then none; Workspace's attribute `EffectsPost` is the name of the one shown: `DemoBlur`, `DemoBloom`, `DemoFocus`, `DemoSunRays`, `DemoGrey` and `DemoWarm` (two `ColorCorrectionEffect`s), `DemoRetro` (a `ColorGradingEffect`) under Lighting, or `DemoClouds` under Terrain. `DemoSunRays` shows by day, looking at the sun. The Baseplate's own `Bloom` and `SunRays` are on but while the demo of the same kind is.

A camera frames one part of a row, 8 stations or fewer, at 1600 by 900 from (X, 7, Z + 28) looking at (X, 8.5, Z), with X one of the centres below. The camera for `Explosions` is at (X, 12, Z + 38), looking at (X, 6, Z).

| Key | Row | Z | Centres, X |
|---|---|---|---|
| 1 | `ParticlesLook` | -40 | -120, -56, 8, 72, 128 |
| 2 | `ParticlesMotion` | -90 | -104, -40, 24, 88, 128 |
| 3 | `ParticlesShape` | -140 | -80, -16, 48, 96 |
| 4 | `ParticlesFlipbook` | -190 | -44, 20, 64 |
| 5 | `Beams` | -240 | -108, -44, 20, 84, 128 |
| 6 | `Trails` | -290 | -90, -30, 30, 90 |
| 7 | `Legacy` | -340 | -76, -12, 52, 96 |
| 8 | `Lights` | -390 | -120, -48, 24, 96, 144 |
| 9 | `Explosions` | -465 | -40, 40 |
| 0 | `SetPieces` | -540 | [Each scene](#the-set-pieces) |

### ParticlesLook

`Base` is the soft dot with `Rate` 10, `Lifetime` 2, `Speed` 3 and `Size` 1, on a part 1 stud wide at a height of 2.5. The three `ZOffset` stations have a slab before or behind the particles.

| X | Stations, left to right |
|---|---|
| -120 | `ClassDefault` (nothing set); `Base` (dot, Rate 10, 2 s, Speed 3); `TextureStar` (another TextureContent); `TextureSmoke` (Size 2); `TextureRing` (Size 2); `RateLow` (Rate 2); `RateHigh` (Rate 60); `SizeSmall` (Size 0.3) |
| -56 | `SizeGrows` (Size 0 to 3); `SizeEnvelope` (Size 1.5, envelope 1.2); `SizeKeys` (0.2, 2.5 half way, 0.2); `TransparencyHalf` (0.5); `TransparencyFade` (0 to 1); `TransparencyEnvelope` (0.5, envelope 0.5); `ColorOne` (orange); `ColorTwo` (red to blue) |
| 8 | `ColorFour` (red, yellow, green, blue); `LightEmission0` (orange, Size 2, Rate 20); `LightEmissionHalf` (0.5); `LightEmission1` (1: adds up where they meet); `LightInfluence0` (smoke by a green light); `LightInfluence1` (takes the light's colour); `Brightness3` (Brightness 3, grey); `BrightnessLow` (Brightness 0.3) |
| 72 | `ZOffset0` (behind the slab: hidden); `ZOffset3` (drawn in front of the slab); `ZOffsetMinus3` (before the slab, drawn behind); `Orientation0` (FacingCamera); `Orientation1` (FacingCameraWorldUp); `Orientation2` (VelocityParallel); `Orientation3` (VelocityPerpendicular); `SquashNone` (arrow, Rate 3) |
| 128 | `SquashPlus` (Squash 1: tall); `SquashMinus` (Squash -1: wide); `SquashCurve` (Squash -1.5 to 1.5); `AlphaErosion` (0 to 1); `Warp` (WarpEnabled, scrolling); `Detail` (DetailEnabled) |

### ParticlesMotion

`Base` is the arrow, so a particle shows which way up it is; its dot is at the arrow's right. The wind is 8, 0, 0.

| X | Stations, left to right |
|---|---|
| -104 | `Base` (arrow, Rate 10, 2 s, Speed 3); `LifetimeShort` (Lifetime 0.5); `LifetimeRange` (Lifetime 0.2 to 4); `SpeedZero` (Speed 0); `SpeedRange` (Speed 1 to 7); `SpeedNegative` (Speed -3); `SpreadBoth` (SpreadAngle 30, 30); `SpreadX` (SpreadAngle 60, 0) |
| -40 | `SpreadY` (SpreadAngle 0, 60); `SpreadAll` (SpreadAngle 180, 180); `AccelerationDown` (Acceleration 0, -6, 0); `AccelerationSide` (Acceleration 2, 0, 0); `Drag` (Drag 3, Speed 10); `DragNegative` (Drag -1, Speed 1); `Rotation90` (Rotation 90); `RotationRange` (Rotation -180 to 180) |
| 24 | `RotSpeed` (RotSpeed 180); `RotSpeedNegative` (RotSpeed -180); `MovingBase` (moving, not locked); `MovingLocked` (LockedToPart); `MovingInherits` (VelocityInheritance 1); `MovingInheritsHalf` (VelocityInheritance 0.5); `TimeScaleSlow` (TimeScale 0.25); `TimeScaleZero` (TimeScale 0 after 2 s) |
| 88 | `WindOff` (Drag 2, wind ignored); `WindOn` (WindAffectsDrag, wind 8, 0, 0); `OnAttachment` (on an Attachment); `OnTurnedAttachment` (Attachment turned by 45); `OnTurnedPart` (part turned by 45); `EmitBurst` (Enabled off, Emit(20)); `ToggleEnabled` (2 s on, 2 s off); `ClearTimer` (Clear every 4 s) |
| 128 | `TweenRate` (Rate tweened 2 to 60); `PulseSize` (Size and Color each frame) |

### ParticlesShape

Each emitting part is a clear blue block of 3 by 3 by 3 unless its label says, and particles go from white to orange as they age.

| X | Stations, left to right |
|---|---|
| -80 | `EmissionTop` (EmissionDirection Top, Box); `EmissionBottom` (EmissionDirection Bottom); `EmissionLeft` (EmissionDirection Left); `EmissionRight` (EmissionDirection Right); `EmissionFront` (EmissionDirection Front); `EmissionBack` (EmissionDirection Back); `BoxVolume` (Volume, Speed 0); `BoxSurface` (Surface, Speed 0) |
| -16 | `SphereVolume` (Volume, Speed 0); `SphereSurface` (Surface, Speed 0); `CylinderVolume` (Volume, Speed 0); `CylinderSurface` (Surface, Speed 0); `DiscVolume` (Volume, Speed 0); `DiscSurface` (Surface, Speed 0); `SphereOutward` (surface of a Sphere); `SphereInward` (surface of a Sphere) |
| 48 | `SphereInAndOut` (surface of a Sphere); `BoxInward` (surface of a Box); `CylinderOutward` (surface of a Cylinder); `DiscOutward` (surface of a Disc); `SpherePartial05` (ShapePartial 0.5, Speed 0); `SpherePartial0` (ShapePartial 0, Speed 0); `CylinderPartial05` (ShapePartial 0.5, Speed 0); `CylinderPartial0` (ShapePartial 0, Speed 0) |
| 96 | `DiscPartial05` (ShapePartial 0.5, Speed 0); `DiscPartial1` (ShapePartial 1, Speed 0); `LongBox` (part of 6 by 1 by 1); `LongCylinder` (part of 6 by 1 by 1) |

### ParticlesFlipbook

The sheets have numbered frames, so the order can be read. A particle stands still, and one at a time lives unless the label says.

| X | Stations, left to right |
|---|---|
| -44 | `LayoutNone` (the whole sheet); `Grid4x4` (Loop, 4 a second); `Grid2x2` (Loop, 4 a second); `Grid8x8` (Loop, 16 a second); `Custom4x2` (FlipbookSizeX 4, Y 2); `ModeLoop` (2x2, 2 a second, 4 s); `ModeOneShot` (as ModeLoop); `ModePingPong` (as ModeLoop) |
| 20 | `ModeRandom` (as ModeLoop); `OneShot4x4` (16 frames in 4 s); `FramerateZero` (FlipbookFramerate 0); `FramerateFast` (FlipbookFramerate 12); `FramerateRange` (1 to 12, two at once); `StartRandom` (FlipbookStartRandom); `StartRandomStill` (and Framerate 0); `BlendOff` (2x2, 1 a second) |
| 64 | `BlendOn` (FlipbookBlendFrames); `BurstOneShot` (a puff, 1.5 s, blended); `BurstMany` (Rate 4, Speed 2) |

### Beams

`Base` faces the camera, opaque and 1.5 wide, between two posts 6 apart; its arrows point the way the texture runs, from `Attachment0`, the blue end, to `Attachment1`, the orange one. A line runs along the image's top edge, so a flip shows.

| X | Stations, left to right |
|---|---|
| -108 | `ClassDefault` (only the attachments set); `Base` (Wrap, length 2, speed 0); `NoTexture` (TextureContent empty); `CurveSize0` (4, Attachment0 turned up); `CurveSize1` (4, Attachment1 turned down); `CurveBoth` (both 4: an arch); `CurveS` (4 and 4, both turned up); `CurveMinus` (both -4: hangs) |
| -44 | `Segments2` (an arch, Segments 2); `Segments4` (an arch, Segments 4); `Segments40` (an arch, Segments 40); `Width0` (Width0 3); `Width1` (Width1 0); `ColorThree` (red, white, blue); `TransparencyEnds` (1, 0, 1); `ModeStretch` (TextureLength 1) |
| 20 | `ModeStretch3` (TextureLength 3); `ModeStatic` (Static, length 2); `ModeWrap4` (Wrap, length 4); `SpeedPlus` (TextureSpeed 1); `SpeedMinus` (TextureSpeed -1); `SpeedStretch` (Stretch 1, speed 0.5); `SpeedStatic` (Static, speed 1); `FaceCameraOff` (attachments not turned) |
| 84 | `FaceCameraOffTurned` (turned by 90 about X); `Twisted` (one end turned by 90 about X); `LightEmission1` (orange, over a stripe); `LightEmission0` (the same at 0); `LightInfluence1` (lit by the world); `Brightness3` (grey, Brightness 3); `ZOffset0` (behind the slab); `ZOffset2` (ZOffset 2: over the slab) |
| 128 | `ToggleEnabled` (2 s on, 2 s off); `Energy` (LightEmission 1, speed 2); `MovingEnd` (Attachment1 moves) |

### Trails

Each `Mover` goes clockwise round a circle of 3 studs with its attachments 1.6 apart, across the circle's edge; at `EdgeOn` and `FaceCamera` they are apart in depth, so a flat ribbon is seen from its edge. `Footprints` and `GroundWrap` lie on the ground.

| X | Stations, left to right |
|---|---|
| -90 | `ClassDefault` (only the attachments set); `Base` (Lifetime 1.5, Stretch); `NoTexture` (TextureContent empty); `LifetimeShort` (Lifetime 0.4); `ColorTwo` (yellow to red); `TransparencyFade` (0 to 1) |
| -30 | `WidthTaper` (WidthScale 1 to 0); `WidthBulge` (WidthScale 0.2, 1.5, 0.2); `ModeStretch` (arrows, TextureLength 1); `ModeStretch3` (arrows, TextureLength 3); `ModeWrap` (Wrap, TextureLength 2); `ModeStatic` (Static, TextureLength 2) |
| 30 | `MinLength` (MinLength 2); `MaxLength` (MaxLength 4); `EdgeOn` (attachments apart in depth); `FaceCamera` (the same with FaceCamera); `LightEmission1` (orange); `LightInfluence1` (lit by the world) |
| 90 | `Brightness3` (grey, Brightness 3); `ToggleEnabled` (2 s on, 2 s off); `ClearTimer` (Clear every 4 s); `LongLife` (Lifetime 6: over itself); `Footprints` (Static, round on the ground); `GroundWrap` (the same with Wrap) |

### Legacy

Each is on a part at a height of 2.5, but `FireDown` and `SmokeDown` at 10.

| X | Stations, left to right |
|---|---|
| -76 | `FireDefault` (Size 5, Heat 9); `FireSmall` (Size 2); `FireLarge` (Size 12); `FireHot` (Heat 25); `FireCold` (Heat 0); `FireDown` (Heat -10); `FireColor` (Color green); `FireSecondary` (SecondaryColor blue) |
| -12 | `FireSlow` (TimeScale 0.25); `FireOnAttachment` (on an Attachment, turned by 45); `FireOff` (Enabled off); `SparklesDefault` (nothing set); `SparklesColor` (SparkleColor yellow); `SparklesSlow` (TimeScale 0.25); `SparklesOnAttachment` (on an Attachment); `SparklesToggle` (2 s on, 2 s off) |
| 52 | `SmokeDefault` (Size 1, Opacity 0.5, Rise 1); `SmokeSmall` (Size 0.1); `SmokeLarge` (Size 4); `SmokeThick` (Opacity 1); `SmokeThin` (Opacity 0.1); `SmokeFast` (RiseVelocity 10); `SmokeDown` (RiseVelocity -3); `SmokeColor` (Color red) |
| 96 | `SmokeSlow` (TimeScale 0.25); `SmokeOnAttachment` (on an Attachment, turned by 45); `SmokeOff` (Enabled off) |

### Lights

Each lamp is 5 studs up in a bay with a pale floor and walls, the back wall 6 studs behind it. An orange pillar stands before the wall where shadows are compared.

| X | Stations, left to right |
|---|---|
| -120 | `PointDefault` (Range 8, Brightness 1); `PointBase` (Range 12, Brightness 2); `PointRange4` (Range 4); `PointRange30` (Range 30); `PointBright` (Brightness 10); `PointColor` (Color blue) |
| -48 | `PointNoShadow` (Shadows off); `PointShadow` (Shadows on); `PointOff` (Enabled off); `PointToggle` (2 s on, 2 s off); `PointOnAttachment` (Attachment 3 studs to the left); `SpotDefault` (Front, Angle 90, Range 16) |
| 24 | `SpotBase` (Brightness 4); `SpotNarrow` (Angle 30); `SpotWide` (Angle 150); `SpotDown` (Face Bottom); `SpotShort` (Range 7); `SpotNoShadow` (Shadows off) |
| 96 | `SpotShadow` (Shadows on); `SpotOnAttachment` (Attachment turned down by 45); `SurfaceDefault` (a sheet of 6 by 3); `SurfaceBase` (Brightness 4); `SurfaceAngle0` (Angle 0); `SurfaceAngle180` (Angle 180) |
| 144 | `SurfaceDown` (Face Bottom); `SurfaceShadow` (Shadows on) |

### Explosions

Each station has loose blocks round an orange mark, where the blast is. The two `Joints` stations have a wall of blocks joined by `WeldConstraint`s. `HitCounted` counts `Explosion.Hit` on a label.

| X | Stations, left to right |
|---|---|
| -40 | `ClassDefault` (BlastRadius 4); `WideRadius` (BlastRadius 9); `LowPressure` (BlastPressure 50000, BlastRadius 6); `NoPressure` (BlastPressure 0, BlastRadius 6) |
| 40 | `JointsBroken` (welded wall, DestroyJointRadiusPercent 1); `JointsKept` (welded wall, DestroyJointRadiusPercent 0); `NotVisible` (Visible off, BlastRadius 6); `HitCounted` (Hit counted, TimeScale 0.3) |

## The set pieces

Each is a Folder in `SetPieces`, at Z -540.

| Scene | X | Camera from, looking at | Holds |
|---|---|---|---|
| `Campfire` | -150 | (-150, 6, -520), (-150, 5, -540) | `Fire`, `Smoke`, embers in the wind and flame licks on `Hearth`, with a `PointLight` that flickers and casts shadows |
| `Waterfall` | -100 | (-100, 9, -508), (-100, 8, -540) | Three curved `Beam`s between `Top` and `Bottom` that scroll down; mist, drops and ripples where they land |
| `Portal` | -50 | (-50, 7, -520), (-50, 6, -540) | A swirl locked to its part, a glow behind it, flipbook puffs towards +Z, sparks inward from the rim, two arcs and a light |
| `Sword` | 0 | (0, 8, -516), (0, 5, -540) | A blade with a `Trail` and glints, swung about its handle |
| `Rocket` | 50 | (50, 14, -492), (50, 14, -540) | `Fire` with `Heat` -18, exhaust locked to the nozzle, a plume, a vapour `Trail` that widens, and a light |
| `Rain` | 100 | (100, 9, -508), (100, 8, -540) | Streaks from a plate at 22 studs, rings and specks on the ground, fog, and a street lamp. Particles pass through the roof |
| `Bomb` | 150 | (150, 10, -506), (150, 6, -540) | A fuse on a bomb before a stack of crates; an `Explosion`, a ring and debris |

## The scripts

The client's are in `StarterPlayerScripts`, one for each thing, so that one that fails stops no other. Times are from when a script starts, by `os.clock()`.

| Script | What it does |
|---|---|
| `TimeOfDay`, `GoToRow` | The keys |
| `MoveEmitters`, `MoveTrails`, `MoveBeamEnd` | Move the `Mover`s and `MovingEnd.End1`, once round in 3 seconds |
| `EmitBursts` | `ParticlesMotion.EmitBurst`: `Emit(20)` every 2 seconds, first at 2 |
| `ClearEmitter`, `ClearTrail` | `Clear` on each `ClearTimer` every 4 seconds, first at 4 |
| `ToggleEnabled` | `ParticlesMotion`, `Beams` and `Trails.ToggleEnabled`, `Legacy.SparklesToggle` and `Lights.PointToggle`: on until 2, off until 4, and so on |
| `FreezeTime` | `ParticlesMotion.TimeScaleZero`: `TimeScale` 1 until 2, 0 until 4, and so on |
| `TweenRate`, `PulseSize` | Tween a `Rate` between 2 and 60, 2 seconds each way; set a new `Size` and `Color` each frame |
| `Flicker` | The campfire's light |
| `SwingSword` | Every 2 seconds: down in the first 0.35, back between 0.8 and 1.8 |
| `FlyRocket` | Every 8 seconds: up from 1 to 4.5, down by 7.5, engine off until 8 |
| `BombBurst` | `Emit` on the bomb's ring and debris when the bomb is hidden |

The server's are in `ServerScriptService`:

| Script | What it does |
|---|---|
| `Explosions` | The first station blows up at 3 seconds and each next one a second later, to 10; then each again every 8 seconds. The blocks are put back 6 seconds after a blast |
| `Bomb` | Blows up at 4 seconds and every 8 after; the bomb and its crates are back 6 seconds after |

## The images

Each is `assets/<id>.png`. White or grey, with the shape in the alpha and white under what is clear, but for the warp map.

| Id | Image |
|---|---|
| 900090000000001 | Soft dot, 128 square |
| 900090000000002 | Star, 128 square |
| 900090000000003 | Smoke puff, 256 square |
| 900090000000004 | Flame, tip up, 256 square |
| 900090000000005 | Sheet of 4 by 4 numbered frames, 1024 square |
| 900090000000006 | Sheet of 4 by 4 frames of a puff that opens and thins, 1024 square |
| 900090000000007 | Sheet of 2 by 2 numbered frames, 1024 square |
| 900090000000008 | Sheet of 8 by 8 numbered frames, 1024 square |
| 900090000000009 | Sheet of 4 by 2 numbered frames, 1024 by 512 |
| 900090000000010 | Two arrows pointing right, a line along the top and one at each end, 256 by 128; tiles across |
| 900090000000011 | Energy beam, 512 by 128; tiles across |
| 900090000000012 | Trail streaks, solid at the left and thin at the right, 256 by 64 |
| 900090000000013 | Two boot prints that walk right, 256 by 128; tiles across |
| 900090000000014 | Rain streak, brightest at the foot, 64 by 256 |
| 900090000000015 | Ring, 256 square |
| 900090000000016 | Arrow pointing up with a dot at its right, 128 square |
| 900090000000017 | Warp map, noise in red and green, 256 square; tiles both ways |
| 900090000000018 | Falling water, streaks across, 512 by 256; tiles across |
| 900090000000019 | Swirl of three arms, 256 square |

They are not on Roblox, so Studio shows none of them: a comparison needs the files uploaded and the ids changed in a copy. `ClassDefault` of `ParticlesLook` keeps Roblox's own image, which we replace with ours.

## What to compare with Studio

- Which way a `Beam`'s width lies with `FaceCamera` off: `FaceCameraOff` against `FaceCameraOffTurned`, and `Twisted`.
- Which end of an image is at a trail's head, and which edge at `Attachment0`, in each `TextureMode`; the same for a beam's edge.
- Whether a `Static` beam moves with `TextureSpeed`, and how far a cycle goes in each mode.
- How `Squash` changes the two sides, and how an arrow lies in each `Orientation`.
- Which way `SpreadAngle`'s X and Y open for each `EmissionDirection`.
- The axis of a `Cylinder` and a `Disc`, which end `ShapePartial` narrows, and where `Inward` particles go past the middle.
- The frame a `Random` flipbook goes to next, and whether `PingPong` shows its end frames twice.
- Size, colour, speed and number of the particles of `Fire`, `Smoke`, `Sparkles` and `Explosion` at each value, which no public page gives.
- How each light falls off with distance, and how soft the edge of a `SpotLight`'s cone is.
- How far the blocks fly at each `BlastPressure`, and whether both pieces of a weld must be in reach for it to break.
