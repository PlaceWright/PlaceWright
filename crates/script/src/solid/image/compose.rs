//! `ComposeDecalAsync`: layers of maps laid one over the other, each by how solid its
//! colour map is, as one set of maps for a decal.

use std::rc::Rc;

use placewright_core::made::Made;
use placewright_core::picture::MOST_SIDE;

use super::draw::Source;
use super::paint::{Paint, Rgba, ALPHA_BLEND, BLEND_SOURCE_OVER, DEFAULT};
use super::{is_here, keep, source, From};
use crate::runtime::Shared;

/// The maps of a layer: the key of each, the property of a decal it comes to, and what
/// is under the first layer that has one.
pub(in crate::solid) const MAPS: [(&str, &str, Rgba); 5] = [
    ("ColorMap", "TextureContent", [0.0; 4]),
    ("RoughnessMap", "RoughnessMapContent", [1.0; 4]),
    ("MetalnessMap", "MetalnessMapContent", [0.0, 0.0, 0.0, 1.0]),
    ("NormalMap", "NormalMapContent", [0.5, 0.5, 1.0, 1.0]),
    ("EmissiveMap", "EmissiveMaskContent", [0.0, 0.0, 0.0, 1.0]),
];

/// One layer, its maps in the order of [`MAPS`], the first of which every layer has.
#[derive(Clone)]
pub(in crate::solid) struct Layer {
    pub maps: [Option<From>; MAPS.len()],
    /// How much of its maps the decal shows each way, and from where.
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

/// The files of the maps layers come to, in the order of [`MAPS`]: none where no layer
/// has the map. `None` while an image has still to come.
pub(in crate::solid) fn compose(
    s: &Shared,
    layers: &[Layer],
) -> mlua::Result<Option<[Option<Rc<str>>; MAPS.len()]>> {
    // Each is asked for before any is waited for.
    let maps = layers.iter().flat_map(|layer| layer.maps.iter().flatten());
    if maps.filter(|map| !is_here(s, map)).count() > 0 {
        return Ok(None);
    }
    let mut read: Vec<[Option<Source>; MAPS.len()]> = Vec::new();
    for layer in layers {
        let mut maps = [const { None }; MAPS.len()];
        for (map, from) in maps.iter_mut().zip(&layer.maps) {
            if let Some(from) = from {
                *map = source(s, from)?;
            }
        }
        read.push(maps);
    }
    {
        // Once before all of them, as nothing names them until the last is made.
        let model = s.model.borrow();
        Made::of(&model).tidy(&model);
    }
    let mut made = [const { None }; MAPS.len()];
    for (index, made) in made.iter_mut().enumerate() {
        let with: Vec<_> = layers.iter().zip(&read).collect();
        if let Some((size, rgba)) = flattened(&with, index) {
            *made = Some(keep(s, size, &rgba)?);
        }
    }
    Ok(Some(made))
}

/// One map of all the layers that have it, as large as the largest of them.
fn flattened(
    layers: &[(&Layer, &[Option<Source>; MAPS.len()])],
    index: usize,
) -> Option<([u32; 2], Vec<u8>)> {
    let sizes = layers
        .iter()
        .filter_map(|(_, maps)| Some(maps[index].as_ref()?.size));
    let size = sizes.reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])?;
    let size = size.map(|side| side.min(MOST_SIDE));
    let under = MAPS[index].2.map(|share| (share * 255.0).round() as u8);
    let mut rgba = under.repeat(size[0] as usize * size[1] as usize);
    let paint = Paint {
        combine: if index == 0 {
            BLEND_SOURCE_OVER
        } else {
            ALPHA_BLEND
        },
        alpha: DEFAULT,
    };
    for (layer, maps) in layers {
        let (Some(map), Some(color)) = (&maps[index], &maps[0]) else {
            continue;
        };
        for (n, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let at = [n as u32 % size[0], n as u32 / size[0]];
            let uv = [0, 1].map(|axis| {
                let along = (at[axis] as f32 + 0.5) / size[axis] as f32;
                (along * layer.scale[axis] + layer.offset[axis]).rem_euclid(1.0)
            });
            let Some(shown) = sampled(map, uv) else {
                continue;
            };
            if index == 0 {
                paint.put(pixel, shown, 1.0);
            } else if let Some(over) = sampled(color, uv) {
                paint.put(pixel, [shown[0], shown[1], shown[2], over[3]], 1.0);
            }
        }
    }
    Some((size, rgba))
}

fn sampled(map: &Source, uv: [f32; 2]) -> Option<Rgba> {
    let at = [0, 1].map(|n| {
        let side = map.size[n] as f32;
        (uv[n] * side).clamp(0.0, side - 1e-3)
    });
    map.at(at, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(pixel: [u8; 4], size: [u32; 2]) -> Option<Source> {
        let rgba = pixel.repeat((size[0] * size[1]) as usize);
        Some(Source { size, rgba })
    }

    #[test]
    fn a_layer_covers_those_below_by_its_colour_map() {
        let layer = Layer {
            maps: [const { None }; 5],
            scale: [1.0; 2],
            offset: [0.0; 2],
        };
        let below = [
            plain([255, 0, 0, 255], [2, 2]),
            plain([200, 0, 0, 255], [4, 1]),
            None,
            None,
            None,
        ];
        // The left half of the upper one is clear, and it is rough nowhere.
        let above = [
            Some(Source {
                size: [2, 1],
                rgba: vec![0, 0, 255, 0, 0, 0, 255, 255],
            }),
            None,
            plain([255, 0, 0, 255], [2, 2]),
            None,
            None,
        ];
        let layers = [(&layer, &below), (&layer, &above)];
        let (size, color) = flattened(&layers, 0).unwrap();
        assert_eq!(size, [2, 2]);
        assert_eq!(color[..8], [255, 0, 0, 255, 0, 0, 255, 255]);
        let (size, rough) = flattened(&layers, 1).unwrap();
        assert_eq!((size, rough[12]), ([4, 1], 200));
        let (_, metal) = flattened(&layers, 2).unwrap();
        assert_eq!((metal[0], metal[4]), (0, 255));
        assert!(flattened(&layers, 3).is_none());
    }
}
