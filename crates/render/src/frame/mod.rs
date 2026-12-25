//! The data that describes one picture.

pub(crate) mod frame_timer;
pub(crate) mod globals;
pub(crate) mod plan;
pub mod quality;
pub(crate) mod stamps;

use std::rc::Rc;

use crate::frame::plan::srgb_to_linear;
use crate::math;
use crate::{Adorn, Effects, GuiLayer, MapKind, Post, Terrain};

/// A colour with red, green and blue from 0 to 1, in sRGB as a script would write it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Color {
    pub const WHITE: Color = Color::new(1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::new(0.0, 0.0, 0.0);

    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    /// The colour in linear light.
    pub(crate) fn linear(self) -> [f32; 3] {
        [self.r, self.g, self.b].map(srgb_to_linear)
    }

    /// Its channels held to 0 to 1, in linear light if `linear` and else as they are:
    /// a target that encodes sRGB itself takes the first.
    pub(crate) fn channels(self, linear: bool) -> [f32; 3] {
        let held = [self.r, self.g, self.b].map(|channel| channel.clamp(0.0, 1.0));
        if linear {
            held.map(srgb_to_linear)
        } else {
            held
        }
    }
}

/// A position and a rotation: where something is and which way it is turned.
///
/// The rotation is a row-major 3 by 3 matrix. Its columns are the directions of the
/// thing's own X (right), Y (up) and Z (back) axes in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: [f32; 3],
    pub rotation: [[f32; 3]; 3],
}

impl Transform {
    /// At the origin, not turned.
    pub const IDENTITY: Transform = Transform {
        position: [0.0; 3],
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    /// At `position`, not turned.
    pub const fn at(position: [f32; 3]) -> Self {
        Transform {
            position,
            rotation: Self::IDENTITY.rotation,
        }
    }

    /// The world direction of the local axis `index`: 0 is X, 1 is Y, 2 is Z.
    pub fn axis(&self, index: usize) -> [f32; 3] {
        [
            self.rotation[0][index],
            self.rotation[1][index],
            self.rotation[2][index],
        ]
    }

    /// The world direction a camera with this transform looks along: its -Z.
    pub fn look(&self) -> [f32; 3] {
        let back = self.axis(2);
        [-back[0], -back[1], -back[2]]
    }

    /// A local direction turned into the world.
    pub fn direction_to_world(&self, local: [f32; 3]) -> [f32; 3] {
        let row = |r: [f32; 3]| r[0] * local[0] + r[1] * local[1] + r[2] * local[2];
        [
            row(self.rotation[0]),
            row(self.rotation[1]),
            row(self.rotation[2]),
        ]
    }

    /// A local point placed in the world.
    pub fn point_to_world(&self, local: [f32; 3]) -> [f32; 3] {
        let turned = self.direction_to_world(local);
        [
            turned[0] + self.position[0],
            turned[1] + self.position[1],
            turned[2] + self.position[2],
        ]
    }
}

/// The eye the picture is seen through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Where the eye is. It looks along its -Z with its Y up.
    pub transform: Transform,
    /// The vertical field of view, in degrees.
    pub field_of_view: f32,
    /// Half of how many studs up and down the picture takes in where every line of sight
    /// runs beside the others, so that nothing is smaller for being far, whatever the
    /// field of view. `None` for an eye that sees as one does.
    pub parallel: Option<f32>,
    /// How many times as much the picture takes in across and down as it would were its
    /// pixels square.
    pub takes_in: [f32; 2],
}

impl Camera {
    /// Half of what a picture `aspect` times as wide as it is tall takes in across and
    /// up, in studs: one stud ahead of the eye, or everywhere for one that is parallel.
    pub fn half_size(&self, aspect: f32) -> [f32; 2] {
        let half = match self.parallel {
            Some(half) if half.is_finite() => half.max(0.001),
            _ => math::half_height(self.field_of_view),
        };
        let [across, up] = self.takes_in.map(math::shape);
        [half * math::shape(aspect) * across, half * up]
    }

    /// A place that things are as far from, one against another, as they are from the eye.
    /// It is the eye, or far behind it for one that is parallel, to which what stands
    /// further to the side is no further off.
    pub fn seen_from(&self) -> [f32; 3] {
        const FAR_BEHIND: f32 = 20_000.0;
        let eye = self.transform.position;
        if self.parallel.is_none() {
            return eye;
        }
        let look = self.transform.look();
        [0, 1, 2].map(|i| eye[i] - look[i] * FAR_BEHIND)
    }
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            transform: Transform::IDENTITY,
            field_of_view: 70.0,
            parallel: None,
            takes_in: [1.0; 2],
        }
    }
}

/// One of the six faces of a block, named for the local axis it faces along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Face {
    /// +X.
    Right,
    /// +Y.
    Top,
    /// +Z.
    Back,
    /// -X.
    Left,
    /// -Y.
    Bottom,
    /// -Z.
    Front,
}

impl Face {
    /// Every face, in the order the block's mesh holds them.
    pub const ALL: [Face; 6] = [
        Face::Right,
        Face::Top,
        Face::Back,
        Face::Left,
        Face::Bottom,
        Face::Front,
    ];

    /// The face's place in [`Face::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The local direction the face points along, out of the block.
    pub fn normal(self) -> [f32; 3] {
        match self {
            Face::Right => [1.0, 0.0, 0.0],
            Face::Top => [0.0, 1.0, 0.0],
            Face::Back => [0.0, 0.0, 1.0],
            Face::Left => [-1.0, 0.0, 0.0],
            Face::Bottom => [0.0, -1.0, 0.0],
            Face::Front => [0.0, 0.0, -1.0],
        }
    }

    /// The local direction an image on the face runs from its left edge to its right.
    ///
    /// Seen from outside the block, a side face has the block's +Y at the image's top;
    /// the top face has -Z there and the bottom face +Z.
    pub fn u_axis(self) -> [f32; 3] {
        match self {
            Face::Right => [0.0, 0.0, -1.0],
            Face::Left => [0.0, 0.0, 1.0],
            Face::Top | Face::Bottom | Face::Back => [1.0, 0.0, 0.0],
            Face::Front => [-1.0, 0.0, 0.0],
        }
    }

    /// The local direction an image on the face runs from its top edge to its bottom.
    pub fn v_axis(self) -> [f32; 3] {
        match self {
            Face::Top => [0.0, 0.0, 1.0],
            Face::Bottom => [0.0, 0.0, -1.0],
            Face::Right | Face::Left | Face::Back | Face::Front => [0.0, -1.0, 0.0],
        }
    }
}

/// How an image is laid over a face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tiling {
    /// Once, stretched over the whole face.
    Stretch,
    /// Repeated. One copy covers `studs_per_tile` studs across and down, whatever the
    /// size of the face; the first copy starts at the face's top left corner, moved
    /// left and up by `offset_studs`.
    Repeat {
        studs_per_tile: [f32; 2],
        offset_studs: [f32; 2],
    },
}

/// An image on one face of a block, drawn over the block's own colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub face: Face,
    /// The name the image was given to the renderer under.
    pub image: Rc<str>,
    pub tiling: Tiling,
    /// Multiplies the image's colour.
    pub tint: Color,
    /// 0 shows the image as it is, 1 hides it.
    pub transparency: f32,
    pub placing: Placing,
    /// Of the images on one face, those with a lower number lie under the others, and
    /// of those with the same the first.
    pub order: i32,
    /// The images that say more than its colour. Only a block with a [`Model`] shows
    /// them, and only on it is an image `pixelated`.
    pub maps: Option<Box<Maps>>,
    /// Whether its pixels keep their edges when it is drawn larger than it is.
    pub pixelated: bool,
}

/// How an image is moved on its face, after its [`Tiling`]: turned about the middle of
/// the face or tile, then made so many times as fine, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placing {
    /// Clockwise, in degrees.
    pub turn: f32,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

impl Default for Placing {
    fn default() -> Placing {
        Placing {
            turn: 0.0,
            scale: [1.0; 2],
            offset: [0.0; 2],
        }
    }
}

/// The images that say how a surface takes the light, each by the name it was given to
/// the renderer under.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Maps {
    pub normal: Option<Rc<str>>,
    pub roughness: Option<Rc<str>>,
    pub metalness: Option<Rc<str>>,
    /// How much of `light` each place gives off by itself.
    pub glow: Option<Rc<str>>,
    /// The light, against the light of day: linear red, green and blue.
    pub light: [f32; 3],
}

impl Maps {
    /// The images it names, each with what it is held as.
    fn named(&self) -> [Option<(&Rc<str>, MapKind)>; 4] {
        [
            (&self.normal, MapKind::Normal),
            (&self.roughness, MapKind::Grey),
            (&self.metalness, MapKind::Grey),
            (&self.glow, MapKind::Grey),
        ]
        .map(|(name, kind)| Some((name.as_ref()?, kind)))
    }
}

impl Surface {
    /// The images it names, each with what it is held as where it lies on a [`Model`].
    pub fn maps(&self) -> [Option<(&Rc<str>, MapKind)>; 5] {
        let named = self.maps.as_deref().map_or([None; 4], Maps::named);
        let [normal, rough, metal, glow] = named;
        let color = Some((&self.image, MapKind::Over));
        [color, normal, rough, metal, glow]
    }

    /// The surface as what covers a mesh.
    pub(crate) fn skin(&self, alpha: AlphaMode) -> Skin {
        Skin {
            color: Some(self.image.clone()),
            maps: self.maps.as_deref().cloned().unwrap_or_default(),
            alpha,
            tint: self.tint,
            shines_as_material: self.maps.is_none(),
            lay: Lay::Own,
            pixelated: self.pixelated,
        }
    }
}

/// What a block is made of, which sets the pattern, the relief and the shine of its
/// faces. The names are those of the `Material` enum's items that a part can have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Material {
    #[default]
    Plastic,
    SmoothPlastic,
    Neon,
    Wood,
    WoodPlanks,
    Marble,
    Basalt,
    Slate,
    CrackedLava,
    Concrete,
    Limestone,
    Granite,
    Pavement,
    Brick,
    Pebble,
    Cobblestone,
    Rock,
    Sandstone,
    CorrodedMetal,
    DiamondPlate,
    Foil,
    Metal,
    Grass,
    LeafyGrass,
    Sand,
    Fabric,
    Snow,
    Mud,
    Ground,
    Asphalt,
    Salt,
    Ice,
    Glacier,
    Glass,
    ForceField,
    Cardboard,
    Carpet,
    CeramicTiles,
    ClayRoofTiles,
    RoofShingles,
    Leather,
    Plaster,
    Rubber,
}

impl Material {
    /// Every material, in the order of their numbers in the shader.
    pub const ALL: [Material; 43] = [
        Material::Plastic,
        Material::SmoothPlastic,
        Material::Neon,
        Material::Wood,
        Material::WoodPlanks,
        Material::Marble,
        Material::Basalt,
        Material::Slate,
        Material::CrackedLava,
        Material::Concrete,
        Material::Limestone,
        Material::Granite,
        Material::Pavement,
        Material::Brick,
        Material::Pebble,
        Material::Cobblestone,
        Material::Rock,
        Material::Sandstone,
        Material::CorrodedMetal,
        Material::DiamondPlate,
        Material::Foil,
        Material::Metal,
        Material::Grass,
        Material::LeafyGrass,
        Material::Sand,
        Material::Fabric,
        Material::Snow,
        Material::Mud,
        Material::Ground,
        Material::Asphalt,
        Material::Salt,
        Material::Ice,
        Material::Glacier,
        Material::Glass,
        Material::ForceField,
        Material::Cardboard,
        Material::Carpet,
        Material::CeramicTiles,
        Material::ClayRoofTiles,
        Material::RoofShingles,
        Material::Leather,
        Material::Plaster,
        Material::Rubber,
    ];

    /// The material's name, as the `Material` enum spells it.
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    /// The material with this name, if there is one.
    pub fn named(name: &str) -> Option<Material> {
        Material::ALL
            .into_iter()
            .find(|material| material.name() == name)
    }

    /// The material's number in the shader.
    pub fn number(self) -> u32 {
        self as u32
    }
}

/// What is moulded into one face of a block, over its material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Finish {
    /// Nothing.
    #[default]
    Smooth,
    /// A raised boss in every stud.
    Studs,
    /// A hollow in every stud.
    Inlets,
    /// Bosses and hollows in turn, as a chequerboard.
    Universal,
    /// Crossed grooves.
    Grooves,
}

impl Finish {
    /// The finish's number in the shader, which fits in three bits.
    pub fn number(self) -> u32 {
        self as u32
    }
}

/// The solid a block is drawn as, inside its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Shape {
    /// The box itself.
    #[default]
    Block,
    /// An upright cylinder with its top and bottom rims rounded off: the head of a
    /// blocky character. It fills the box, so it is as wide, tall and deep as the box.
    Head,
    /// The box with its edges and corners rounded off, by the block's `bevel`.
    Bevelled,
    /// The ball that fills the box: a sphere in a cube, stretched in any other.
    Ball,
    /// The cylinder that fills the box, round about the block's X axis.
    Cylinder,
    /// Half the box, cut from the bottom of its front (-Z) edge to the top of its back
    /// (+Z) edge: the slope faces up and to the front.
    Wedge,
    /// A third of the box: a pyramid on its bottom face whose peak stands over the
    /// corner at +X and -Z.
    CornerWedge,
}

impl Block {
    /// Whether it casts a shadow though it is not drawn solid.
    pub(crate) fn casts_faded(&self) -> bool {
        self.faded_here && self.cast_shadow && self.material != Material::ForceField
    }
}

/// One part: a box, or a shape that fills one.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// The centre and the turn.
    pub transform: Transform,
    /// The full length along the block's own X, Y and Z, in studs.
    pub size: [f32; 3],
    /// What is drawn inside that box.
    pub shape: Shape,
    /// For a [`Shape::Bevelled`] block, the radius its edges are rounded with, in
    /// studs: never drawn as more than half its shortest side.
    pub bevel: f32,
    pub color: Color,
    /// 0 is solid, 1 is invisible.
    pub transparency: f32,
    /// Whether it keeps the sun off what lies behind it. Only a solid block does.
    pub cast_shadow: bool,
    /// Whether it is see-through to this player alone, being solid in the game, as the
    /// player's own character is in first person. It then casts the shadow it would if
    /// it were solid.
    pub faded_here: bool,
    pub material: Material,
    /// How much of the sky's images it mirrors in place of its own look, 0 to 1.
    pub reflectance: f32,
    /// What is moulded into each face, in the order of [`Face::ALL`].
    pub finish: [Finish; 6],
    pub surfaces: Vec<Surface>,
    /// The custom mesh drawn in its place, if it has one.
    pub model: Option<Box<Model>>,
}

/// A custom mesh drawn in place of a block, with none of the block's finish. The block's
/// surfaces lie on it, each on what of it is turned towards the surface's face. It is drawn once the renderer has been given it; a block whose mesh cannot
/// be had is drawn as the block it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The name the mesh was given to the renderer under.
    pub mesh: Rc<str>,
    pub fit: Fit,
    /// Where the bones that bend the mesh are, by name, each in the block's own space.
    /// Empty for a mesh that is drawn as it was made.
    pub pose: Vec<(Rc<str>, Transform)>,
    /// How far each of a face's controls is, by its number in
    /// [`FACE_CONTROLS`](placewright_mesh::FACE_CONTROLS), 0 to 1: those that are not 0.
    /// Only a mesh with a face to move heeds them.
    pub face: Vec<(u8, f32)>,
    /// Whether the back of a face shows.
    pub double_sided: bool,
    /// The images on it. Without them it is drawn as the block's material.
    pub skin: Option<Skin>,
    pub shade: Shade,
    pub fidelity: Fidelity,
}

/// Which of a custom mesh's levels of detail is drawn. One of a single level is drawn
/// whole however far it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fidelity {
    /// A lesser one the further it is from the camera.
    Automatic,
    /// The fullest.
    #[default]
    Precise,
    /// One step less than at that distance.
    Performance,
}

/// What the colours of a custom mesh's vertices are to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shade {
    /// They darken what is drawn.
    #[default]
    Times,
    /// They are what it is painted, and multiply the block's colour alone.
    Paint,
    /// Nothing.
    None,
}

/// How large a custom mesh is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Stretched so that the box round it is the block's.
    Fill,
    /// At its own size times the block's size, about its own origin.
    Times,
}

/// The images on a custom mesh, each by the name it was given to the renderer under.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub color: Option<Rc<str>>,
    pub maps: Maps,
    pub alpha: AlphaMode,
    /// Multiplies the colour image.
    pub tint: Color,
    /// Whether the surface shines as the block's material does where no image says
    /// otherwise, and not as plain plastic.
    pub shines_as_material: bool,
    pub lay: Lay,
    /// Whether the images' pixels keep their edges when they are drawn larger than they
    /// are.
    pub pixelated: bool,
}

/// Where the images on a mesh lie.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lay {
    /// Where the mesh itself says.
    #[default]
    Own,
    /// Repeated over each side, a copy so many studs wide and high whatever the size of
    /// the block, as a material is.
    Tiled {
        studs: f32,
        /// Whether the copies are mixed so that the eye finds no repeat.
        organic: bool,
    },
}

/// What the alpha of a mesh's colour image says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlphaMode {
    /// How much of the image covers the block's own colour.
    #[default]
    Overlay,
    /// How much of the mesh is there to see: on a solid block, all or nothing.
    Transparency,
    /// How much of the tint the image takes.
    TintMask,
    /// Nothing.
    Opaque,
}

impl Skin {
    /// The images it names, each with what it is held as.
    pub fn maps(&self, transparency: f32) -> [Option<(&Rc<str>, MapKind)>; 5] {
        let color = match self.alpha {
            AlphaMode::Overlay => MapKind::Over,
            AlphaMode::Transparency if transparency > 0.0 => MapKind::Over,
            AlphaMode::Transparency => MapKind::Cut,
            AlphaMode::TintMask | AlphaMode::Opaque => MapKind::Color,
        };
        let [normal, rough, metal, glow] = self.maps.named();
        let color = self.color.as_ref().map(|name| (name, color));
        [color, normal, rough, metal, glow]
    }
}

/// The haze between the eye and what it sees, as an `Atmosphere` states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// How thick the air is, 0 to 1.
    pub density: f32,
    /// How far the haze takes on the sky behind it, 0 to 1.
    pub offset: f32,
    /// The colour of the haze.
    pub color: Color,
    /// The colour of the haze away from the sun, used with `glare` and `haze`.
    pub decay: Color,
    pub glare: f32,
    pub haze: f32,
    /// How far from the eye it begins, in studs.
    pub start_distance: f32,
}

/// The older fog, which there is only without an [`Atmosphere`]: none of it up to
/// `start` studs from the eye, growing evenly to hide everything at `end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: Color,
    pub start: f32,
    pub end: f32,
}

/// The sky, as a `Sky` states it: six images round the eye, the sun, the moon and
/// the stars. An image is named as a surface names one.
#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    /// Seen looking along +Z.
    pub back: Option<Rc<str>>,
    /// Seen looking along -Y.
    pub down: Option<Rc<str>>,
    /// Seen looking along -Z.
    pub front: Option<Rc<str>>,
    /// Seen looking along -X.
    pub left: Option<Rc<str>>,
    /// Seen looking along +X.
    pub right: Option<Rc<str>>,
    /// Seen looking along +Y.
    pub up: Option<Rc<str>>,
    pub sun: Option<Rc<str>>,
    pub moon: Option<Rc<str>>,
    /// How wide the sun's image is, in degrees.
    pub sun_angular_size: f32,
    /// How wide the moon's image is, in degrees.
    pub moon_angular_size: f32,
    /// How many stars a night sky has.
    pub star_count: u32,
    /// Whether the sun, the moon and the stars are drawn.
    pub celestial_bodies_shown: bool,
    /// How the images are turned: the rows of a rotation. The sun, the moon and the
    /// stars stay where they are.
    pub turn: [[f32; 3]; 3],
}

/// The light on the scene, as the `Lighting` service states it. Nothing here is
/// worked out: the renderer decides what each number does to the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// The direction from the scene towards the sun. It is below the horizon at night.
    pub sun_direction: [f32; 3],
    /// The direction from the scene towards the moon.
    pub moon_direction: [f32; 3],
    /// How strong the sun is.
    pub brightness: f32,
    /// The light everything gets, and all that what stands under a roof does.
    pub ambient: Color,
    /// The light everything under the open sky gets, never less than `ambient`. Left
    /// out of account without `global_shadows`.
    pub outdoor_ambient: Color,
    /// A tint on what faces the sun.
    pub color_shift_top: Color,
    /// A tint on what faces away from it.
    pub color_shift_bottom: Color,
    /// Whether the sun casts shadows.
    pub global_shadows: bool,
    /// How blurred a shadow's edge is, 0 to 1.
    pub shadow_softness: f32,
    /// Whether a shadow's edge is as wide as if light were kept in voxels, whatever
    /// the softness.
    pub voxel_shadows: bool,
    /// Stops of exposure: each whole number doubles the light.
    pub exposure_compensation: f32,
    /// How much of the sky's own light falls on the scene, 0 to 1.
    pub environment_diffuse_scale: f32,
    /// How much of the sky is mirrored in the scene, 0 to 1.
    pub environment_specular_scale: f32,
    pub atmosphere: Option<Atmosphere>,
    pub fog: Option<Fog>,
    pub sky: Option<Sky>,
    /// The light of a [`Viewport`]'s picture, in place of everything above but the sky,
    /// which is then only what things mirror.
    pub plain: Option<PlainLight>,
}

/// Light with no sun, sky or air: the same from all round, and one light from afar. The
/// picture shows it as it is, with no exposure and no tone curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlainLight {
    /// The light every face gets.
    pub ambient: Color,
    /// The light on a face square to it.
    pub light: Color,
    /// The way that light goes. One of no length lights nothing.
    pub direction: [f32; 3],
}

impl PlainLight {
    /// Light that shows nothing.
    pub const NONE: PlainLight = PlainLight {
        ambient: Color::BLACK,
        light: Color::BLACK,
        direction: [0.0; 3],
    };
}

impl Default for Lighting {
    /// Plain daylight: the sun of 14:00 on the equator, no sky, no haze, no shadows.
    fn default() -> Self {
        Lighting {
            sun_direction: [-0.458_53, 0.794_20, -0.398_75],
            moon_direction: [0.458_53, -0.794_20, -0.398_75],
            brightness: 1.0,
            ambient: Color::new(0.5, 0.5, 0.5),
            outdoor_ambient: Color::new(0.5, 0.5, 0.5),
            color_shift_top: Color::new(0.0, 0.0, 0.0),
            color_shift_bottom: Color::new(0.0, 0.0, 0.0),
            global_shadows: false,
            shadow_softness: 0.5,
            voxel_shadows: false,
            exposure_compensation: 0.0,
            environment_diffuse_scale: 0.0,
            environment_specular_scale: 0.0,
            atmosphere: None,
            fog: None,
            sky: None,
            plain: None,
        }
    }
}

/// A picture within the picture: what a part of an interface shows of a world of its
/// own. It is drawn again only when it is another.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewport {
    /// What the [paint](crate::GuiPaint::View) that shows it names it.
    pub name: Rc<str>,
    /// Its width and height in pixels.
    pub size: [u32; 2],
    /// The blocks, the camera and the lighting of this are drawn, over nothing: where
    /// there is no block the picture is clear.
    pub frame: Rc<Frame>,
}

/// Everything the renderer needs to draw one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// What shows where there is no sky image.
    pub clear: Color,
    pub camera: Camera,
    pub lighting: Lighting,
    pub blocks: Vec<Block>,
    /// What marks some of the blocks out, at most 255 of them.
    pub highlights: Vec<Highlight>,
    /// The voxel terrain, if the place has any.
    pub terrain: Option<Terrain>,
    /// The game's clock, in seconds: what moves by itself, such as the water's waves,
    /// is placed by it.
    pub time: f64,
    /// The colour laid over the picture's edges, if there is one.
    pub vignette: Option<Vignette>,
    /// The particles, beams, trails and lights in the world, if there are any.
    pub effects: Option<Rc<Effects>>,
    /// What is done to the picture once the world is drawn, and the clouds in its sky.
    pub post: Post,
    /// The adornments over the world.
    pub adorns: Vec<Adorn>,
    /// The interfaces, in the order drawn: those over the picture above the vignette
    /// and beneath the pointer, those in the world among what can be seen through.
    pub gui: Vec<GuiLayer>,
    /// The pictures within the interfaces.
    pub viewports: Vec<Viewport>,
    /// The mouse pointer, if the picture is to hold one.
    pub pointer: Option<Pointer>,
}

/// Marks blocks out from the rest of the picture: a fill over them, and an outline round
/// the shape they make together. A block is in one highlight at most.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    pub fill: Color,
    /// 0 hides what is under the fill, 1 shows no fill.
    pub fill_transparency: f32,
    pub outline: Color,
    pub outline_transparency: f32,
    /// Whether it shows through what stands before the blocks.
    pub on_top: bool,
    /// The place among the frame's highlights of the one round this one, if what this
    /// marks is part of what that does.
    pub inside: Option<usize>,
    /// The places among the frame's blocks of those it marks.
    pub blocks: Vec<usize>,
}

/// A colour laid over the finished picture and under the pointer: none of it in the
/// middle, growing towards the edges and strongest in the corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignette {
    pub color: Color,
    /// How much of the colour a corner takes, from 0, none, to 1.
    pub strength: f32,
}

/// The mouse pointer as part of the picture: an image drawn flat over everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointer {
    /// The name the image was given to the renderer under.
    pub image: Rc<str>,
    /// Its left and top edges, in pixels from the picture's top left.
    pub position: [f32; 2],
    /// Its width and height in pixels.
    pub size: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::{Face, Finish, Material, Transform};
    use crate::math::cross;

    #[test]
    fn materials_are_numbered_in_order_and_found_by_name() {
        for (index, material) in Material::ALL.into_iter().enumerate() {
            assert_eq!(material.number() as usize, index);
            assert_eq!(Material::named(&material.name()), Some(material));
        }
        assert_eq!(Material::default(), Material::Plastic);
        assert_eq!(Material::Plastic.number(), 0);
        assert_eq!(Material::named("Water"), None);
        assert_eq!(Finish::default().number(), 0);
    }

    #[test]
    fn an_image_is_not_mirrored_on_any_face() {
        // Seen from outside, right crossed with up points at the viewer.
        for face in Face::ALL {
            let down = face.v_axis();
            let up = [-down[0], -down[1], -down[2]];
            assert_eq!(cross(face.u_axis(), up), face.normal(), "{face:?}");
        }
    }

    #[test]
    fn faces_are_numbered_in_order() {
        for (index, face) in Face::ALL.into_iter().enumerate() {
            assert_eq!(face.index(), index);
        }
    }

    #[test]
    fn a_quarter_turn_about_y_looks_along_minus_x() {
        // Columns: right is -Z, up is Y, back is +X.
        let turned = Transform {
            position: [1.0, 2.0, 3.0],
            rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        };
        assert_eq!(turned.look(), [-1.0, 0.0, 0.0]);
        assert_eq!(turned.axis(0), [0.0, 0.0, -1.0]);
        assert_eq!(turned.point_to_world([0.0, 0.0, -2.0]), [-1.0, 2.0, 3.0]);
    }
}
