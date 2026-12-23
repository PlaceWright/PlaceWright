//! The post effects under `Lighting` and the camera, and the terrain's `Clouds`, read
//! into frame data.

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Bloom, Clouds, Color, Focus, Post, SunRays, NO_GRADE};

use crate::lighting::{child, color, flag, number};

/// The parts of red, green and blue that make a colour's grey.
const GREY: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// What is done to the picture: every `PostEffect` turned on under `Lighting` or the
/// camera. The strongest `BlurEffect` and `BloomEffect` count, the first of each
/// other kind, and every `ColorCorrectionEffect`, one after the other. `time` is the
/// game's clock in seconds, which carries the clouds.
pub fn post(model: &DataModel, time: f64) -> Post {
    let mut post = Post {
        clouds: clouds(model, time),
        ..Post::default()
    };
    let lighting = model.service("Lighting");
    let camera = model.service("Workspace").and_then(|workspace| {
        match model.get(workspace, "CurrentCamera") {
            Ok(Value::Instance(camera)) => camera,
            _ => None,
        }
    });
    for parent in lighting.into_iter().chain(camera) {
        for id in model.children(parent).unwrap_or_default() {
            if flag(model, id, "Enabled") != Some(true) {
                continue;
            }
            let Ok(class) = model.class_name(id) else {
                continue;
            };
            let number = |name: &str| {
                number(model, id, name)
                    .filter(|n| n.is_finite())
                    .unwrap_or(0.0)
            };
            match &*class {
                "BlurEffect" => post.blur = post.blur.max(number("Size")),
                "BloomEffect" => {
                    let bloom = Bloom {
                        intensity: number("Intensity").max(0.0),
                        size: number("Size").clamp(0.0, 56.0),
                        threshold: number("Threshold").max(0.0),
                    };
                    if post
                        .bloom
                        .is_none_or(|other| other.intensity < bloom.intensity)
                    {
                        post.bloom = Some(bloom);
                    }
                }
                "ColorCorrectionEffect" => {
                    let tint = color(model, id, "TintColor").unwrap_or(Color::WHITE);
                    let corrected = correction(
                        number("Brightness"),
                        number("Contrast"),
                        number("Saturation"),
                        [tint.r, tint.g, tint.b],
                    );
                    post.grade = after(&corrected, &post.grade);
                }
                "ColorGradingEffect" if Some(parent) == lighting => {
                    if let Ok(Value::Enum(preset)) = model.get(id, "TonemapperPreset") {
                        post.plain_tones |= preset.value == 1;
                    }
                }
                "DepthOfFieldEffect" if post.focus.is_none() => {
                    post.focus = Some(Focus {
                        distance: number("FocusDistance").max(0.0),
                        radius: number("InFocusRadius").max(0.0),
                        near: number("NearIntensity").clamp(0.0, 1.0),
                        far: number("FarIntensity").clamp(0.0, 1.0),
                    });
                }
                "SunRaysEffect" if post.sun_rays.is_none() => {
                    post.sun_rays = Some(SunRays {
                        intensity: number("Intensity").clamp(0.0, 1.0),
                        spread: number("Spread").clamp(0.0, 1.0),
                    });
                }
                _ => {}
            }
        }
    }
    post
}

/// The grade that brightens, then stretches about middle grey, then strengthens the
/// colours, then tints.
fn correction(brightness: f32, contrast: f32, saturation: f32, tint: [f32; 3]) -> [[f32; 4]; 3] {
    let stretch = 1.0 + contrast;
    let moved = (brightness - 0.5) * stretch + 0.5;
    let kept = (1.0 + saturation).max(0.0);
    let mut out = NO_GRADE;
    for (row, out) in out.iter_mut().enumerate() {
        for (column, cell) in out.iter_mut().take(3).enumerate() {
            let own = if row == column { kept } else { 0.0 };
            *cell = (GREY[column] * (1.0 - kept) + own) * stretch * tint[row];
        }
        // A grey stays as it is, whatever the saturation.
        out[3] = moved * tint[row];
    }
    out
}

/// The grade that does `first`, then `then`.
fn after(then: &[[f32; 4]; 3], first: &[[f32; 4]; 3]) -> [[f32; 4]; 3] {
    let mut out = [[0.0; 4]; 3];
    for (row, out) in out.iter_mut().enumerate() {
        for (column, cell) in out.iter_mut().enumerate() {
            *cell = (0..3).map(|k| then[row][k] * first[k][column]).sum();
        }
        out[3] += then[row][3];
    }
    out
}

/// The terrain's clouds, if they are on.
fn clouds(model: &DataModel, time: f64) -> Option<Clouds> {
    let workspace = model.service("Workspace")?;
    let terrain = child(model, workspace, "Terrain")?;
    let id: InstanceId = child(model, terrain, "Clouds")?;
    if flag(model, id, "Enabled") != Some(true) {
        return None;
    }
    let share = |name: &str| number(model, id, name).unwrap_or(0.0).clamp(0.0, 1.0);
    let wind = match model.get(workspace, "GlobalWind") {
        Ok(Value::Vector3(wind)) if wind.iter().all(|n| n.is_finite()) => wind,
        _ => [0.0; 3],
    };
    // They drift a little in still air. The noise they are made of is looked up
    // against the wind, so they go with it.
    let carried = |along: f32, still: f64| {
        let speed = still + f64::from(along);
        -((speed * time) % 1.0e6) as f32
    };
    Some(Clouds {
        color: color(model, id, "Color").unwrap_or(Color::WHITE),
        cover: share("Cover"),
        density: share("Density"),
        carried: [carried(wind[0], 6.0), carried(wind[2], 2.0)],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn graded(grade: &[[f32; 4]; 3], color: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|row| {
            let row = grade[row];
            row[0] * color[0] + row[1] * color[1] + row[2] * color[2] + row[3]
        })
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn a_correction_shifts_stretches_greys_and_tints() {
        let color = [0.2, 0.5, 0.8];
        let with = |b, c, s, t| graded(&correction(b, c, s, t), color);
        assert!(near(with(0.0, 0.0, 0.0, [1.0; 3]), color));
        assert!(near(with(0.1, 0.0, 0.0, [1.0; 3]), [0.3, 0.6, 0.9]));
        assert!(near(with(0.0, 1.0, 0.0, [1.0; 3]), [-0.1, 0.5, 1.1]));
        assert!(near(with(0.0, 0.0, 0.0, [1.0, 0.5, 0.0]), [0.2, 0.25, 0.0]));
        let grey = with(0.0, 0.0, -1.0, [1.0; 3]);
        assert!((grey[0] - grey[1]).abs() < 1e-5 && (grey[1] - grey[2]).abs() < 1e-5);
    }

    #[test]
    fn effects_count_when_on_under_lighting_or_the_camera() {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let lighting = model.create_service("Lighting").unwrap();
        let workspace = model.create_service("Workspace").unwrap();
        assert_eq!(post(&model, 0.0), Post::default());
        let camera = model.create("Camera").unwrap();
        model.set_parent(camera, Some(workspace)).unwrap();
        model
            .set(workspace, "CurrentCamera", Value::Instance(Some(camera)))
            .unwrap();
        for (parent, size) in [(lighting, 8.0), (camera, 20.0)] {
            let blur = model.create("BlurEffect").unwrap();
            model.set(blur, "Size", Value::Number(size)).unwrap();
            model.set_parent(blur, Some(parent)).unwrap();
        }
        assert_eq!(post(&model, 0.0).blur, 20.0);
        let own = model.children(camera).unwrap()[0];
        model.set(own, "Enabled", Value::Bool(false)).unwrap();
        assert_eq!(post(&model, 0.0).blur, 8.0);
    }
}
