//! The materials a voxel can be made of.

/// A terrain material, by the number a place file stores for it.
///
/// The numbers of grass, brick and ice were checked against what Studio reads from the
/// terrain fixture; the rest follow the order of `Terrain.MaterialColors`, which runs
/// from grass to pavement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Material(pub u8);

/// File number, name in `Enum.Material`, and that item's number.
const TABLE: [(u8, &str, u32); 23] = [
    (0, "Air", 1792),
    (1, "Water", 2048),
    (2, "Grass", 1280),
    (3, "Slate", 800),
    (4, "Concrete", 816),
    (5, "Brick", 848),
    (6, "Sand", 1296),
    (7, "WoodPlanks", 528),
    (8, "Rock", 896),
    (9, "Glacier", 1552),
    (10, "Snow", 1328),
    (11, "Sandstone", 912),
    (12, "Mud", 1344),
    (13, "Basalt", 788),
    (14, "Ground", 1360),
    (15, "CrackedLava", 804),
    (16, "Asphalt", 1376),
    (17, "Cobblestone", 880),
    (18, "Ice", 1536),
    (19, "LeafyGrass", 1284),
    (20, "Salt", 1392),
    (21, "Limestone", 820),
    (22, "Pavement", 836),
];

impl Material {
    /// No material: an empty voxel.
    pub const AIR: Material = Material(0);
    /// Water, as a file stores a voxel that holds only water.
    pub const WATER: Material = Material(1);
    /// The first solid material.
    pub const GRASS: Material = Material(2);
    /// How many materials there are, air and water among them.
    pub const COUNT: usize = TABLE.len();

    /// Every solid material, from grass to pavement, in the order of
    /// `Terrain.MaterialColors`.
    pub fn solids() -> impl Iterator<Item = Material> {
        TABLE[2..].iter().map(|row| Material(row.0))
    }

    /// The material's name in `Enum.Material`. A slot of a place's own, 23 to 63, is
    /// `Grass`, as `ReadVoxels` gives it; a number past the slots is `Air`.
    pub fn name(self) -> &'static str {
        TABLE[self.row()].1
    }

    /// The number of the material's item in `Enum.Material`, as [`Material::name`].
    pub fn enum_value(self) -> u32 {
        TABLE[self.row()].2
    }

    fn row(self) -> usize {
        match usize::from(self.0) {
            n if n < TABLE.len() => n,
            n if n < crate::SLOTS => 2,
            _ => 0,
        }
    }

    /// The material of that name in `Enum.Material`, if terrain can be made of it.
    pub fn from_name(name: &str) -> Option<Material> {
        TABLE
            .iter()
            .find(|row| row.1 == name)
            .map(|row| Material(row.0))
    }

    /// The material whose item in `Enum.Material` has that number.
    pub fn from_enum_value(value: u32) -> Option<Material> {
        TABLE
            .iter()
            .find(|row| row.2 == value)
            .map(|row| Material(row.0))
    }

    /// Whether the material is laid as cubes: its surface is at its voxels' faces,
    /// however full they are. Studio's ray casts find brick and wood planks so.
    pub fn is_cubic(self) -> bool {
        matches!(self.name(), "Brick" | "WoodPlanks")
    }

    /// Where the material's colour is in `Terrain.MaterialColors`: 0 for grass. None
    /// for air and water, which have no colour there.
    pub fn color_index(self) -> Option<usize> {
        (self.0 >= 2 && usize::from(self.0) < TABLE.len()).then(|| usize::from(self.0) - 2)
    }
}
