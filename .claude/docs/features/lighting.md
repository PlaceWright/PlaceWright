# Lighting and sky

The detail of the lighting row of the [feature list](index.md). The local lights, the post effects and clouds are in [effects](effects.md). How it is built is in [the rendering design](../design/rendering.md#light-shadow-and-sky).

Each line is Built, Partial or Not built, as in the feature list. Every property is read again as it changes, whichever side changes it. The numbers behind the light are fitted to Studio's picture of the Baseplate; what is a guess is in [to verify](../design/to-verify.md).

## `Lighting`

| Member | Status | Note |
|---|---|---|
| `ClockTime`, `TimeOfDay`, `GeographicLatitude` | Built | |
| `GetMinutesAfterMidnight`, `SetMinutesAfterMidnight`, `getMinutesAfterMidnight`, `setMinutesAfterMidnight` | Built | |
| `GetSunDirection`, `GetMoonDirection`, `GetMoonPhase` | Built | The phase is always 0.75 |
| `LightingChanged` | Built | |
| `Ambient`, `OutdoorAmbient` | Built | `Ambient` alone where a roof shuts out the sky, and everywhere with `GlobalShadows` off |
| `Brightness`, `ExposureCompensation` | Built | |
| `ColorShift_Top`, `ColorShift_Bottom` | Built | |
| `EnvironmentDiffuseScale`, `EnvironmentSpecularScale` | Built | |
| `GlobalShadows`, `ShadowSoftness` | Built | |
| `FogColor`, `FogStart`, `FogEnd` | Built | Not where there is an `Atmosphere`, as Roblox documents |
| `Technology`, `LightingStyle`, `PrioritizeLightingQuality` | Built | The older ones have the soft, blocky shadows of a six-stud grid; the rest is one renderer |
| `Outlines`, `ShadowColor` | | Of no effect, as in Roblox today |
| `ExtendLightRangeTo120` | Built | A local light reaches as far as its `Range` says, to 120 |
| `AmbientOcclusionIntensity`, `LightAttenuationMode` | Not built | In the reflection data and on no public page. Corners are not darkened |
| The shadow of `Clouds` on the ground | | None, on purpose: no public page and no announcement of Roblox's says its clouds cast one, only that they shade themselves |

## `Atmosphere`

| Property | Status |
|---|---|
| `Density`, `Offset`, `Color`, `Decay`, `Glare`, `Haze` | Built |
| `StartDistance` | Built |

## `Sky`

| Property | Status | Note |
|---|---|---|
| `SkyboxBk`, `SkyboxDn`, `SkyboxFt`, `SkyboxLf`, `SkyboxRt`, `SkyboxUp` and the `Content` spelling of each | Built | |
| `SkyboxOrientation` | Built | |
| `SunTextureId`, `MoonTextureId`, `SunAngularSize`, `MoonAngularSize`, `CelestialBodiesShown`, `StarCount` | Built | With no image of the game's own they are our originals |

