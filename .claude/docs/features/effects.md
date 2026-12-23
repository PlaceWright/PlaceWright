# Effects

The detail of the effects rows of the [feature list](index.md): particles, beams, trails, local lights, explosions, post effects and clouds. How it is built is in [the effects design](../design/effects.md); [the effects place](../effects-place.md) shows the first five.

Each line is Built, Partial or Not built, as in the feature list. The lists hold every property, method and event that the public class pages give. None of it has been compared with Studio; what is a guess is in [to verify](../design/to-verify.md).

## Classes

| Class | Status | Note |
|---|---|---|
| `ParticleEmitter` | Built | |
| `Beam`, `Trail` | Built | |
| `Fire`, `Smoke`, `Sparkles` | Built | The look is ours. The older spellings of some properties are missing; see below |
| `Explosion` | Partial | Leaves no crater in terrain; `ExplosionType` is not read |
| `PointLight`, `SpotLight`, `SurfaceLight` | Built | |
| `BlurEffect`, `BloomEffect`, `DepthOfFieldEffect`, `SunRaysEffect` | Built | |
| `ColorCorrectionEffect` | Built | But for a colour table, which no public page describes |
| `ColorGradingEffect` | Partial | The retro tones are a guess |
| `Clouds` | Partial | Cast no shadow and do not show in water |
| `Atmosphere` | Partial | `Density` and `Color` alone |
| `Highlight` | Not built | |

`Enabled`, `Color` and every other property below is read each time a script changes it, unless its line says otherwise.

## `ParticleEmitter`

| Property or method | Status | Note |
|---|---|---|
| `Texture`, `TextureContent` | Built | An empty one shows nothing |
| `Color`, `Size`, `Transparency`, `Squash` | Built | Every keypoint and envelope, over a particle's life |
| `Brightness`, `LightEmission`, `LightInfluence` | Built | |
| `ZOffset` | Built | |
| `Orientation` | Built | All four |
| `Rate`, `Lifetime`, `Speed`, `Rotation`, `RotSpeed`, `SpreadAngle` | Built | `Rate` is held to 400, and lowered with the quality level |
| `Acceleration`, `Drag`, `VelocityInheritance`, `LockedToPart` | Built | |
| `WindAffectsDrag`, with `Workspace.GlobalWind` | Built | |
| `EmissionDirection` | Built | |
| `Shape`, `ShapeStyle`, `ShapeInOut`, `ShapePartial` | Built | |
| `FlipbookLayout`, `FlipbookMode`, `FlipbookFramerate`, `FlipbookStartRandom`, `FlipbookBlendFrames`, `FlipbookSizeX`, `FlipbookSizeY` | Built | |
| `FlipbookIncompatible` | Not built | The message Studio shows for an image that does not fit |
| `TimeScale`, `Enabled` | Built | |
| `LocalTransparencyModifier` | Built | |
| `AlphaErosion` | Built | In the reflection data and on no public page |
| `WarpContent` and `DetailContent`, with the 17 other properties that begin with `Warp`, `Detail` or `BaseWarp` | Not built | Two further images over a particle; in the reflection data and on no public page |
| `VelocitySpread` | Not built | Deprecated |
| `Emit`, `Clear` | Partial | On the client. Called on the server they do nothing on the clients |

## `Beam`

| Property or method | Status | Note |
|---|---|---|
| `Attachment0`, `Attachment1`, `CurveSize0`, `CurveSize1`, `Segments` | Built | |
| `Width0`, `Width1`, `FaceCamera` | Built | |
| `Texture`, `TextureContent`, `TextureMode`, `TextureLength`, `TextureSpeed` | Built | With no image it is a plain ribbon |
| `Color`, `Transparency` | Built | Along the beam |
| `Brightness`, `LightEmission`, `LightInfluence`, `ZOffset` | Built | |
| `Enabled`, `LocalTransparencyModifier` | Built | |
| `SetTextureOffset` | Partial | On the client, as `Emit` |

## `Trail`

| Property or method | Status | Note |
|---|---|---|
| `Attachment0`, `Attachment1`, `Lifetime`, `MinLength`, `MaxLength` | Built | |
| `WidthScale`, `FaceCamera` | Built | |
| `Texture`, `TextureContent`, `TextureMode`, `TextureLength` | Built | |
| `Color`, `Transparency` | Built | Over a piece's life |
| `Brightness`, `LightEmission`, `LightInfluence` | Built | |
| `Enabled`, `LocalTransparencyModifier` | Built | What is laid down stays when it is turned off |
| `Clear` | Partial | On the client, as `Emit` |

## `Fire`, `Smoke` and `Sparkles`

| Property | Status | Note |
|---|---|---|
| `Fire`: `Size`, `Heat`, `Color`, `SecondaryColor` | Built | |
| `Smoke`: `Size`, `RiseVelocity`, `Opacity`, `Color` | Built | |
| `Sparkles`: `SparkleColor` | Built | |
| `Enabled`, `TimeScale`, `LocalTransparencyModifier` | Built | |
| `Fire.size` and `Sparkles.Color` | Not built | Deprecated spellings: the first is an error, the second reads as nil |

## `Explosion`

| Property or event | Status | Note |
|---|---|---|
| `Position`, `BlastRadius` | Built | Goes off once, as it enters `Workspace` |
| `BlastPressure` | Built | Throws parts that are not anchored |
| `DestroyJointRadiusPercent` | Built | Breaks joints, and so kills characters without a `ForceField` |
| `Visible`, `TimeScale`, `LocalTransparencyModifier` | Built | |
| `ExplosionType` | Not built | Terrain is left as it is |
| `Hit` | Built | |

## The local lights

| Property | Status | Note |
|---|---|---|
| `Color`, `Brightness`, `Enabled`, `Range` | Built | `Range` is held to 60 |
| `Shadows` | Built | From quality level 3, for the lights that show most |
| `SpotLight.Face`, `SpotLight.Angle` | Built | |
| `SurfaceLight.Face`, `SurfaceLight.Angle` | Built | |

They light parts, meshes, terrain, grass and effects. They stand in a part or an `Attachment`.

## Post effects

Under `Lighting` or the current `Camera`.

| Property | Status | Note |
|---|---|---|
| `BlurEffect.Size` | Built | The strongest one shows |
| `BloomEffect`: `Intensity`, `Size`, `Threshold` | Built | The strongest one shows |
| `DepthOfFieldEffect`: `FocusDistance`, `InFocusRadius`, `NearIntensity`, `FarIntensity` | Built | What is seen through is as sharp as what is behind it |
| `SunRaysEffect`: `Intensity`, `Spread` | Built | |
| `ColorCorrectionEffect`: `Brightness`, `Contrast`, `Saturation`, `TintColor` | Built | Every one there is, one after another |
| `ColorCorrectionEffect`: `ColorLutContent`, `ColorLutIntensity` | Not built | In the reflection data and on no public page |
| `ColorGradingEffect.TonemapperPreset` | Partial | Under `Lighting`; `Retro` is a plain cut at white |

## `Clouds` and `Atmosphere`

| Property | Status | Note |
|---|---|---|
| `Clouds`: `Cover`, `Density`, `Color`, `Enabled` | Built | Under `Terrain`. They drift with `GlobalWind` |
| `Atmosphere.Density`, `Atmosphere.Color` | Built | |
| `Atmosphere`: `Offset`, `Haze`, `Glare`, `Decay`, `StartDistance` | Not built | |
