//! The `Terrain`'s methods. Numbers marked as Studio's are what Studio gave for the
//! same calls in the scratch area of the terrain fixture.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_script::{OutputLevel, Runtime};
use placewright_terrain::{Live, Material, Voxel};

struct World {
    model: Rc<RefCell<DataModel>>,
    runtime: Runtime,
    output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
    terrain: InstanceId,
}

/// Prints every voxel of a region that holds anything, as `x y z material solid
/// liquid` from `ReadVoxelChannels`, places counted from the region's corner. Also
/// `rv x y z material amount` from `ReadVoxels`.
const PRELUDE: &str = r#"
local t = workspace.Terrain
local W, Rk, A, G = Enum.Material.Water, Enum.Material.Rock, Enum.Material.Air, Enum.Material.Grass
local function show(lo, hi, plain)
    local r = Region3.new(lo, hi)
    local ch = t:ReadVoxelChannels(r, 4, {"SolidMaterial", "SolidOccupancy", "LiquidOccupancy"})
    local m, o, l = ch.SolidMaterial, ch.SolidOccupancy, ch.LiquidOccupancy
    local s = ch.Size
    local any = false
    for x = 1, s.X do for y = 1, s.Y do for z = 1, s.Z do
        if o[x][y][z] > 0 or l[x][y][z] > 0 then
            any = true
            print(string.format("%d %d %d %s %.4f %.4f", x - 1, y - 1, z - 1, m[x][y][z].Name, o[x][y][z], l[x][y][z]))
        end
    end end end
    if plain then
        local mm, oo = t:ReadVoxels(r, 4)
        for x = 1, s.X do for y = 1, s.Y do for z = 1, s.Z do
            if oo[x][y][z] > 0 then
                print(string.format("rv %d %d %d %s %.4f", x - 1, y - 1, z - 1, mm[x][y][z].Name, oo[x][y][z]))
            end
        end end end
    end
    if not any then print("empty") end
end
-- Voxel (4, 0, 0) and its row along X.
local C = CFrame.new(18, 2, 2)
local function row(plain) show(Vector3.new(0, 0, 0), Vector3.new(32, 16, 16), plain) end
local function cube(size, material) t:FillBlock(C, Vector3.new(size, size, size), material) end
local function wipe() t:FillBlock(CFrame.new(0, 0, 0), Vector3.new(256, 256, 256), A) end
"#;

impl World {
    fn new() -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let behavior = Value::enum_item("SignalBehavior", 1);
        model.set(workspace, "SignalBehavior", behavior).unwrap();
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, Some(workspace)).unwrap();
        model.take_pending();
        let model = Rc::new(RefCell::new(model));
        let output = Rc::new(RefCell::new(Vec::new()));
        let sink = output.clone();
        let runtime = Runtime::new(model.clone(), move |level: OutputLevel, text: &str| {
            sink.borrow_mut().push((level, text.to_owned()));
        })
        .unwrap();
        World {
            model,
            runtime,
            output,
            terrain,
        }
    }

    /// Runs a chunk after the prelude and gives what it printed, failing on an error.
    fn run(&self, source: &str) -> Vec<String> {
        self.output.borrow_mut().clear();
        self.runtime
            .run_source("test", &format!("{PRELUDE}\n{source}"));
        let output = self.output.borrow();
        let errors: Vec<&String> = output
            .iter()
            .filter(|(level, _)| *level == OutputLevel::Error)
            .map(|(_, text)| text)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    /// The message of the error a call raises.
    fn error(&self, call: &str) -> String {
        let lines = self.run(&format!(
            "local ok, e = pcall(function() {call} end) print(ok, e)"
        ));
        let line = lines.last().cloned().unwrap_or_default();
        let message = line.strip_prefix("false ").unwrap_or(&line);
        // Drop the position the glue adds, `chunk:line: `.
        match message.split_once(": ") {
            Some((place, rest))
                if place.contains(':') && place.ends_with(|c: char| c.is_ascii_digit()) =>
            {
                rest.to_owned()
            }
            _ => message.to_owned(),
        }
    }

    fn live(&self) -> Rc<RefCell<Live>> {
        self.model
            .borrow()
            .attached::<RefCell<Live>>(self.terrain)
            .unwrap()
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn an_upright_block_fills_each_voxel_by_the_least_it_covers_along_an_axis() {
    let world = World::new();
    // Studio's: a block 6 studs wide centred on a voxel covers a quarter of each
    // neighbour; 2 studs a side fills half a voxel, 1 stud a quarter.
    let cases = [
        ("t:FillBlock(C, Vector3.new(6, 4, 4), G)", "rv 3 0 0 Grass 0.2539\nrv 4 0 0 Grass 1.0000\nrv 5 0 0 Grass 0.2539"),
        ("t:FillBlock(C, Vector3.new(5, 4, 4), G)", "rv 3 0 0 Grass 0.1289\nrv 4 0 0 Grass 1.0000\nrv 5 0 0 Grass 0.1289"),
        ("cube(2, G)", "rv 4 0 0 Grass 0.5039"),
        ("cube(1, G)", "rv 4 0 0 Grass 0.2539"),
        ("cube(3, G)", "rv 4 0 0 Grass 0.7500"),
        ("t:FillBlock(C, Vector3.new(3, 1, 3), G)", "rv 4 0 0 Grass 0.2539"),
        ("t:FillBlock(C + Vector3.new(0.5, 0, 0), Vector3.new(4, 4, 4), G)", "rv 4 0 0 Grass 0.8750\nrv 5 0 0 Grass 0.1289"),
        ("t:FillBlock(C + Vector3.new(1, 0, 0), Vector3.new(4, 4, 4), G)", "rv 4 0 0 Grass 0.7500\nrv 5 0 0 Grass 0.2539"),
        (
            "t:FillBlock(C + Vector3.new(1, 2, 0), Vector3.new(4, 4, 4), G)",
            "rv 4 0 0 Grass 0.5039\nrv 4 1 0 Grass 0.5039\nrv 5 0 0 Grass 0.2539\nrv 5 1 0 Grass 0.2539",
        ),
    ];
    for (fill, studio) in cases {
        let out = world.run(&format!("wipe() {fill} row(true)"));
        let read: Vec<String> = out.into_iter().filter(|l| l.starts_with("rv")).collect();
        assert_eq!(read, lines(studio), "{fill}");
    }
    // Studio's, for voxel (4, 1, 0) off a corner of a block: still the least along an
    // axis.
    let voxel = "show(Vector3.new(16, 4, 0), Vector3.new(20, 8, 4), true)";
    let cases = [
        (
            "CFrame.new(14.5, 2.5, 2), Vector3.new(4, 4, 4)",
            "rv 0 0 0 Grass 0.1289",
        ),
        (
            "CFrame.new(15, 3, 2), Vector3.new(4, 4, 4)",
            "rv 0 0 0 Grass 0.2539",
        ),
        (
            "CFrame.new(14, 2, 2), Vector3.new(6, 6, 4)",
            "rv 0 0 0 Grass 0.2539",
        ),
    ];
    for (block, studio) in cases {
        let out = world.run(&format!("wipe() t:FillBlock({block}, G) {voxel}"));
        let read: Vec<String> = out.into_iter().filter(|l| l.starts_with("rv")).collect();
        assert_eq!(read, lines(studio), "{block}");
    }
}

#[test]
fn a_turned_block_measures_each_voxel_in_its_own_axes() {
    let world = World::new();
    // Studio's, for blocks turned 45 degrees about Y, centred on voxel (4, 0, 0). The
    // row read is z 0 to 3, so the neighbours at z -1 are not among them.
    let out = world.run(
        "wipe() t:FillBlock(C * CFrame.Angles(0, math.rad(45), 0), Vector3.new(4, 4, 4), G) row(true)",
    );
    let read: Vec<&String> = out.iter().filter(|l| l.starts_with("rv")).collect();
    assert_eq!(
        read,
        [
            "rv 3 0 0 Grass 0.2969",
            "rv 4 0 0 Grass 1.0000",
            "rv 4 0 1 Grass 0.2969",
            "rv 5 0 0 Grass 0.2969"
        ]
    );
    let out = world.run(
        "wipe() t:FillBlock(C * CFrame.Angles(0, math.rad(45), 0), Vector3.new(8, 4, 8), G) row(true)",
    );
    let read: Vec<&String> = out.iter().filter(|l| l.starts_with("rv")).collect();
    assert_eq!(
        read,
        [
            "rv 3 0 0 Grass 0.7930",
            "rv 3 0 1 Grass 0.0898",
            "rv 4 0 0 Grass 1.0000",
            "rv 4 0 1 Grass 0.7930",
            "rv 5 0 0 Grass 0.7930",
            "rv 5 0 1 Grass 0.0898",
        ]
    );
}

#[test]
fn a_ball_is_half_full_where_its_surface_crosses_a_voxel_centre() {
    let world = World::new();
    // Studio's, for balls centred on voxel (4, 4, 4), reading the octant from it.
    let octant = "show(Vector3.new(16, 16, 16), Vector3.new(40, 40, 40), true)";
    let cases = [
        (1.0, "rv 0 0 0 Grass 0.7500"),
        (3.0, "rv 0 0 0 Grass 1.0000\nrv 0 0 1 Grass 0.2539\nrv 0 1 0 Grass 0.2539\nrv 1 0 0 Grass 0.2539"),
        (
            4.0,
            "rv 0 0 0 Grass 1.0000\nrv 0 0 1 Grass 0.5039\nrv 0 1 0 Grass 0.5039\nrv 0 1 1 Grass 0.0898\nrv 1 0 0 Grass 0.5039\nrv 1 0 1 Grass 0.0898\nrv 1 1 0 Grass 0.0898",
        ),
        (
            6.0,
            "rv 0 0 0 Grass 1.0000\nrv 0 0 1 Grass 1.0000\nrv 0 1 0 Grass 1.0000\nrv 0 1 1 Grass 0.5859\nrv 1 0 0 Grass 1.0000\nrv 1 0 1 Grass 0.5859\nrv 1 1 0 Grass 0.5859\nrv 1 1 1 Grass 0.2695",
        ),
    ];
    for (radius, studio) in cases {
        let out = world.run(&format!(
            "wipe() t:FillBall(Vector3.new(18, 18, 18), {radius}, G) {octant}"
        ));
        let read: Vec<String> = out.into_iter().filter(|l| l.starts_with("rv")).collect();
        assert_eq!(read, lines(studio), "radius {radius}");
    }
}

#[test]
fn water_and_solid_meet_as_in_studio() {
    let world = World::new();
    // Studio's, each `solid liquid` from ReadVoxelChannels for voxel (4, 0, 0).
    let cases = [
        ("cube(4, W)", "4 0 0 Air 0.0000 1.0000"),
        ("cube(2, W)", "4 0 0 Air 0.0000 0.5059"),
        ("cube(2, Rk) cube(4, W)", "4 0 0 Rock 0.5059 1.0000"),
        ("cube(4, Rk) cube(4, W)", "4 0 0 Rock 1.0000 0.0000"),
        ("cube(2, Rk) cube(1, W)", "4 0 0 Rock 0.5059 0.2510"),
        ("cube(4, W) cube(2, Rk)", "4 0 0 Air 0.0000 1.0000"),
        ("cube(4, W) cube(4, Rk)", "4 0 0 Rock 1.0000 0.0000"),
        ("cube(2, W) cube(1, Rk)", "4 0 0 Air 0.0000 0.5059"),
        ("cube(2, W) cube(3, Rk)", "4 0 0 Rock 0.7529 0.0000"),
        ("cube(2, W) cube(2, Rk)", "4 0 0 Rock 0.5059 0.0000"),
        ("cube(3, Rk) cube(2, W)", "4 0 0 Rock 0.7529 0.5020"),
        (
            "cube(2, Rk) cube(1, W) cube(3, G)",
            "4 0 0 Grass 0.7529 0.2510",
        ),
        (
            "cube(2, Rk) cube(3, W) cube(4, G)",
            "4 0 0 Grass 1.0000 0.0000",
        ),
        (
            "cube(2, Rk) cube(3, W) cube(3, G)",
            "4 0 0 Grass 0.7529 0.7490",
        ),
        (
            "cube(2, Rk) cube(3, W) cube(1, W)",
            "4 0 0 Rock 0.5059 0.7490",
        ),
        ("cube(2, Rk) cube(1, Rk)", "4 0 0 Rock 0.5059 0.0000"),
        ("cube(2, G) cube(1, Rk)", "4 0 0 Grass 0.5059 0.0000"),
        ("cube(2, G) cube(2, Rk)", "4 0 0 Rock 0.5059 0.0000"),
        ("cube(4, Rk) cube(1, G)", "4 0 0 Rock 1.0000 0.0000"),
    ];
    for (fills, studio) in cases {
        let out = world.run(&format!("wipe() {fills} row()"));
        assert_eq!(out, lines(studio), "{fills}");
    }
}

#[test]
fn air_empties_what_it_reaches_as_far_as_and_trims_the_rest() {
    let world = World::new();
    // Studio's.
    let cases = [
        ("cube(4, Rk) cube(1, A)", "4 0 0 Rock 0.7529 0.0000"),
        ("cube(4, W) cube(1, A)", "4 0 0 Air 0.0000 0.7529"),
        ("cube(4, W) cube(4, A)", "empty"),
        ("cube(1, Rk) cube(2, A)", "empty"),
        ("cube(2, Rk) cube(2, A)", "empty"),
        ("cube(2, Rk) cube(1, A)", "4 0 0 Rock 0.5059 0.0000"),
        ("cube(3, Rk) cube(2, A)", "4 0 0 Rock 0.5020 0.0000"),
        ("cube(3, Rk) cube(1.5, A)", "4 0 0 Rock 0.6275 0.0000"),
        ("cube(1, W) cube(2, A)", "empty"),
        ("cube(3, W) cube(2, A)", "4 0 0 Air 0.0000 0.5020"),
        (
            "cube(2, Rk) cube(4, W) cube(1, A)",
            "4 0 0 Rock 0.5059 1.0000",
        ),
        (
            "cube(2, Rk) cube(4, W) cube(1.5, A)",
            "4 0 0 Rock 0.5059 1.0000",
        ),
        ("cube(2, Rk) cube(4, W) cube(2, A)", "empty"),
        ("cube(1, Rk) cube(3, W) cube(1, A)", "empty"),
        (
            "cube(3, Rk) cube(2, W) cube(1, A)",
            "4 0 0 Rock 0.7529 0.5020",
        ),
        (
            "cube(3, Rk) cube(2, W) cube(2, A)",
            "4 0 0 Rock 0.5020 0.5020",
        ),
        ("cube(3, Rk) cube(2, W) cube(3, A)", "empty"),
    ];
    for (fills, studio) in cases {
        let out = world.run(&format!("wipe() {fills} row()"));
        assert_eq!(out, lines(studio), "{fills}");
    }
    // Studio's: air 6 studs wide through a row of rock takes the middle voxel and a
    // quarter of each neighbour.
    let out = world.run(
        "wipe() t:FillBlock(C, Vector3.new(12, 4, 4), Rk) t:FillBlock(C, Vector3.new(6, 4, 4), A) row()",
    );
    assert_eq!(
        out,
        ["3 0 0 Rock 0.7529 0.0000", "5 0 0 Rock 0.7529 0.0000"]
    );
}

#[test]
fn cylinders_and_wedges_fill_as_in_studio() {
    let world = World::new();
    let octant = "show(Vector3.new(16, 16, 16), Vector3.new(32, 32, 20), true)";
    // Studio's, for cylinders centred on voxel (4, 4, 4).
    let cases = [
        ("4, 4", "rv 0 0 0 Grass 1.0000"),
        ("2, 6", "rv 0 0 0 Grass 1.0000\nrv 1 0 0 Grass 0.5000"),
        ("12, 2", "rv 0 0 0 Grass 0.5000\nrv 0 1 0 Grass 0.5000"),
        ("4, 1", "rv 0 0 0 Grass 0.2500"),
        ("10, 6", "rv 0 0 0 Grass 1.0000\nrv 0 1 0 Grass 1.0000\nrv 1 0 0 Grass 0.5000\nrv 1 1 0 Grass 0.5000"),
        ("8, 3", "rv 0 0 0 Grass 0.7500\nrv 0 1 0 Grass 0.7500"),
        (
            "16, 4.5",
            "rv 0 0 0 Grass 1.0000\nrv 0 1 0 Grass 1.0000\nrv 0 2 0 Grass 1.0000\nrv 1 0 0 Grass 0.1250\nrv 1 1 0 Grass 0.1250\nrv 1 2 0 Grass 0.1250",
        ),
    ];
    for (height_radius, studio) in cases {
        let out = world.run(&format!(
            "wipe() t:FillCylinder(CFrame.new(18, 18, 18), {height_radius}, G) {octant}"
        ));
        let read: Vec<String> = out.into_iter().filter(|l| l.starts_with("rv")).collect();
        assert_eq!(read, lines(studio), "cylinder {height_radius}");
    }
    // Studio's: a cylinder follows its frame's Y axis.
    let out = world.run(&format!(
        "wipe() t:FillCylinder(CFrame.new(18, 18, 18) * CFrame.Angles(0, 0, math.pi / 2), 12, 2, G) {octant}"
    ));
    let read: Vec<&String> = out.iter().filter(|l| l.starts_with("rv")).collect();
    assert_eq!(read, ["rv 0 0 0 Grass 0.5000", "rv 1 0 0 Grass 0.5000"]);

    // Studio's, for wedges, reading the column of voxels at x 4 from (4, 2, 0).
    let column = "show(Vector3.new(16, 8, 0), Vector3.new(20, 32, 24), true)";
    let out = world.run(&format!(
        "wipe() t:FillWedge(CFrame.new(18, 18, 18), Vector3.new(4, 6, 10), G) {column}"
    ));
    let read: Vec<&String> = out.iter().filter(|l| l.starts_with("rv")).collect();
    assert_eq!(
        read,
        [
            "rv 0 1 3 Grass 0.6016",
            "rv 0 1 4 Grass 1.0000",
            "rv 0 1 5 Grass 1.0000",
            "rv 0 2 4 Grass 0.2031",
            "rv 0 2 5 Grass 0.8008",
        ]
    );
    let out = world.run(&format!(
        "wipe() t:FillWedge(CFrame.new(19, 19, 19), Vector3.new(8, 8, 8), G) {column}"
    ));
    let read: Vec<&String> = out.iter().filter(|l| l.starts_with("rv")).collect();
    assert_eq!(
        read,
        [
            "rv 0 1 4 Grass 1.0000",
            "rv 0 1 5 Grass 1.0000",
            "rv 0 2 5 Grass 1.0000"
        ]
    );
}

#[test]
fn read_voxels_gives_arrays_of_the_voxels_a_region_covers() {
    let world = World::new();
    let out = world.run(
        r#"
        local m, o = t:ReadVoxels(Region3.new(Vector3.new(440, 200, 400), Vector3.new(1240, 400, 800)), 4)
        print(m.Size, o.Size, #o, #o[1], #o[1][1], typeof(m.Size), m[1][1][1].Name, o[1][1][1])
        for _, corners in {
            {441, 449}, {442, 450}, {443, 450}, {440, 445}, {440, 446.1}, {440, 441}, {440, 443.9},
        } do
            local r = Region3.new(Vector3.new(corners[1], 200, 400), Vector3.new(corners[2], 204, 404))
            print(t:ReadVoxels(r, 4).Size)
        end
        "#,
    );
    // Studio's: as many voxels along an axis as there are between the voxels holding
    // the two corners.
    assert_eq!(
        out,
        [
            "200, 50, 100 200, 50, 100 200 50 100 Vector3 Air 0",
            "2, 1, 1",
            "2, 1, 1",
            "2, 1, 1",
            "1, 1, 1",
            "1, 1, 1",
            "0, 1, 1",
            "0, 1, 1",
        ]
    );
    // Studio's: it starts at the voxel holding the low corner.
    let out = world.run(
        "wipe() cube(4, Rk) local m, o = t:ReadVoxels(Region3.new(Vector3.new(17, 1, 1), Vector3.new(25, 5, 5)), 4) print(m[1][1][1].Name, o[1][1][1], m[2][1][1].Name)",
    );
    assert_eq!(out, ["Rock 1 Air"]);
}

#[test]
fn reads_and_writes_refuse_what_studio_refuses() {
    let world = World::new();
    let r = "Region3.new(Vector3.new(16, 0, 0), Vector3.new(28, 4, 4))";
    let arr = |a: &str, b: &str, c: &str| format!("{{{{{{{a}}}}},{{{{{b}}}}},{{{{{c}}}}}}}");
    // Studio's messages.
    let cases = [
        (format!("t:ReadVoxels({r}, 8)"), "Resolution has to be 4"),
        (format!("t:ReadVoxels({r})"), "Argument 2 missing or nil"),
        (
            "t:ReadVoxels(Region3.new(Vector3.new(8, 0, 0), Vector3.new(0, 4, 4)), 4)".to_owned(),
            "Region is too large",
        ),
        (
            "t:ReadVoxels(Region3.new(Vector3.new(0, 0, 0), Vector3.new(1024, 260, 1024)), 4)"
                .to_owned(),
            "Region is too large",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 8, {}, {})",
                arr("Rk", "Rk", "Rk"),
                arr("1", "1", "1")
            ),
            "Resolution has to be 4",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {{{{{{Rk}}}},{{{{Rk}}}}}}, {})",
                arr("1", "1", "1")
            ),
            "Bad argument materials to 'WriteVoxels' (3x1x1 array expected)",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {}, {{{{{{1}}}},{{{{1}}}}}})",
                arr("Rk", "Rk", "Rk")
            ),
            "Bad argument occupancy to 'WriteVoxels' (3x1x1 array expected)",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {}, {})",
                arr("Rk", "Rk", "Rk"),
                arr("1", "'x'", "1")
            ),
            "Bad argument occupancy[2][1][1] to 'WriteVoxels' (number expected, got string)",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {}, {})",
                arr("Rk", "5", "Rk"),
                arr("1", "1", "1")
            ),
            "Bad argument materials[2][1][1] to 'WriteVoxels' (Enum.Material expected, got number)",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {{{{{{Rk, Rk}}}},{{{{Rk}}}},{{{{Rk}}}}}}, {})",
                arr("1", "1", "1")
            ),
            "Bad argument materials[1][1] to 'WriteVoxels' (1-element array expected)",
        ),
        (
            format!("t:WriteVoxels({r}, 4, {})", arr("Rk", "Rk", "Rk")),
            "Argument 4 missing or nil",
        ),
        (
            format!("t:WriteVoxels({r}, 4, {}, 5)", arr("Rk", "Rk", "Rk")),
            "Bad argument occupancy to 'WriteVoxels' (3x1x1 array expected)",
        ),
        (
            format!("t:ReadVoxelChannels({r}, 4, {{'Foo'}})"),
            "Unknown channel id 'Foo'",
        ),
        (
            format!("t:ReadVoxelChannels({r}, 4, {{}})"),
            "Argument 3 must be array of channel ids",
        ),
        (
            format!(
                "t:WriteVoxelChannels({r}, 4, {{Foo = {}}})",
                arr("1", "1", "1")
            ),
            "Unknown channel id 'Foo'",
        ),
        (
            format!("t:FillRegion({r}, 8, Rk)"),
            "Resolution has to be 4",
        ),
        (
            format!("t:ReplaceMaterial({r}, 8, Rk, G)"),
            "Resolution has to be 4",
        ),
        (
            "t:FillBlock(C, Vector3.new(4, 4, 4))".to_owned(),
            "Argument 3 missing or nil",
        ),
        (
            "t:FillBlock(Vector3.new(18, 2, 2), Vector3.new(4, 4, 4), Rk)".to_owned(),
            "Unable to cast Vector3 to CoordinateFrame",
        ),
        (
            "t:FillBall(Vector3.new(18, 2, 2), 'x', Rk)".to_owned(),
            "Unable to cast string to float",
        ),
        (
            "t:FillBlock(C, Vector3.new(-4, 4, 4), Rk)".to_owned(),
            "Extents cannot be empty",
        ),
        (
            "t:GetMaterialColor(W)".to_owned(),
            "Unsupported terrain material",
        ),
        (
            "t:GetMaterialColor(A)".to_owned(),
            "Unsupported terrain material",
        ),
        (
            "t:GetMaterialColor(Enum.Material.Plastic)".to_owned(),
            "Invalid terrain material",
        ),
        (
            "t:GetMaterialColor()".to_owned(),
            "Argument 1 missing or nil",
        ),
        (
            "Region3.new(Vector3.zero, Vector3.one):ExpandToGrid(0)".to_owned(),
            "Resolution has to be a positive number",
        ),
        (
            "Region3.new(Vector3.zero, Vector3.one):ExpandToGrid()".to_owned(),
            "Argument 2 missing or nil",
        ),
        (
            "t.FillBlock(C, Vector3.one, Rk)".to_owned(),
            "Expected ':' not '.' calling member function FillBlock",
        ),
    ];
    for (call, studio) in cases {
        assert_eq!(world.error(&call), studio, "{call}");
    }
}

#[test]
fn write_voxels_sets_each_voxel_and_keeps_water_under_a_part_solid() {
    let world = World::new();
    let arr = |a: &str, b: &str, c: &str| format!("{{{{{{{a}}}}},{{{{{b}}}}},{{{{{c}}}}}}}");
    let r = "Region3.new(Vector3.new(16, 0, 0), Vector3.new(28, 4, 4))";
    // Studio's.
    let cases = [
        (
            format!("t:WriteVoxels({r}, 4, {}, {})", arr("Rk", "Rk", "Rk"), arr(".5", "0", ".001")),
            "4 0 0 Rock 0.5020 0.0000\n6 0 0 Rock 0.0039 0.0000",
        ),
        (
            format!("t:WriteVoxels({r}, 4, {}, {})", arr("A", "W", "W"), arr(".5", ".5", ".001")),
            "5 0 0 Air 0.0000 0.5020\n6 0 0 Air 0.0000 0.0039",
        ),
        (
            format!(
                "t:WriteVoxels({r}, 4, {}, {}) t:WriteVoxels({r}, 4, {}, {})",
                arr("Rk", "Rk", "Rk"),
                arr("1.5", "-1", ".25"),
                arr("G", "G", "G"),
                arr(".1", ".1", ".1")
            ),
            "4 0 0 Grass 0.1020 0.0000\n5 0 0 Grass 0.1020 0.0000\n6 0 0 Grass 0.1020 0.0000",
        ),
        // A region off the grid starts at the voxel holding its low corner.
        (
            format!(
                "t:WriteVoxels(Region3.new(Vector3.new(19, 1, 1), Vector3.new(31, 5, 5)), 4, {}, {})",
                arr("Rk", "Rk", "Rk"),
                arr("1", ".5", ".25")
            ),
            "4 0 0 Rock 1.0000 0.0000\n5 0 0 Rock 0.5020 0.0000\n6 0 0 Rock 0.2510 0.0000",
        ),
        // A material terrain cannot be made of is grass.
        (
            format!(
                "t:WriteVoxels({r}, 4, {}, {})",
                arr("Rk", "Enum.Material.Plastic", "Rk"),
                arr("1", "1", "1")
            ),
            "4 0 0 Rock 1.0000 0.0000\n5 0 0 Grass 1.0000 0.0000\n6 0 0 Rock 1.0000 0.0000",
        ),
        (
            "cube(4, W) t:WriteVoxels(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, {{{Rk}}}, {{{.5}}})"
                .to_owned(),
            "4 0 0 Rock 0.5020 1.0000",
        ),
        (
            "cube(2, Rk) cube(4, W) t:WriteVoxels(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, {{{G}}}, {{{.25}}})"
                .to_owned(),
            "4 0 0 Grass 0.2510 0.0000",
        ),
    ];
    for (write, studio) in cases {
        let out = world.run(&format!("wipe() {write} row()"));
        assert_eq!(out, lines(studio), "{write}");
    }
}

#[test]
fn voxel_channels_read_and_write_each_part_of_a_voxel() {
    let world = World::new();
    let one = "Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4))";
    // Studio's, one write after another on voxel (4, 0, 0).
    let steps = [
        (
            "{SolidMaterial = {{{Rk}}}, SolidOccupancy = {{{.5}}}, LiquidOccupancy = {{{.75}}}}",
            "4 0 0 Rock 0.4980 0.7490",
        ),
        ("{LiquidOccupancy = {{{.25}}}}", "4 0 0 Rock 0.4980 0.2471"),
        ("{SolidOccupancy = {{{1}}}}", "4 0 0 Rock 1.0000 0.0000"),
        (
            "{SolidMaterial = {{{Rk}}}, SolidOccupancy = {{{1}}}, LiquidOccupancy = {{{1}}}}",
            "4 0 0 Rock 1.0000 0.0000",
        ),
        (
            "{SolidMaterial = {{{W}}}, SolidOccupancy = {{{1}}}}",
            "4 0 0 Air 0.0000 1.0000",
        ),
    ];
    world.run("wipe()");
    for (channels, studio) in steps {
        let out = world.run(&format!("t:WriteVoxelChannels({one}, 4, {channels}) row()"));
        assert_eq!(out, lines(studio), "{channels}");
    }
    let out = world.run(&format!(
        "local c = t:ReadVoxelChannels({one}, 4, {{'LiquidOccupancy'}}) print(c.Size, c.SolidMaterial, c.LiquidOccupancy[1][1][1])"
    ));
    assert_eq!(out, ["1, 1, 1 nil 1"]);
}

#[test]
fn fill_region_and_replace_material_work_on_whole_voxels() {
    let world = World::new();
    // Studio's.
    let out = world.run(
        "wipe() t:FillRegion(Region3.new(Vector3.new(17, 0, 0), Vector3.new(23, 4, 4)), 4, Rk) row()",
    );
    assert_eq!(out, ["4 0 0 Rock 1.0000 0.0000"]);
    let one = "Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4))";
    let cases = [
        (
            format!("cube(2, Rk) cube(4, W) t:FillRegion({one}, 4, W)"),
            "4 0 0 Air 0.0000 1.0000",
        ),
        (
            format!("cube(2, Rk) cube(4, W) t:FillRegion({one}, 4, A)"),
            "empty",
        ),
        (
            format!("cube(4, W) t:FillRegion({one}, 4, Rk)"),
            "4 0 0 Rock 1.0000 0.0000",
        ),
        (
            format!("cube(2, Rk) t:ReplaceMaterial({one}, 4, Rk, W)"),
            "4 0 0 Air 0.0000 0.5059",
        ),
        (
            format!("cube(4, W) t:ReplaceMaterial({one}, 4, W, Rk)"),
            "4 0 0 Rock 1.0000 0.0000",
        ),
        (
            format!("t:FillRegion({one}, 4, Enum.Material.Plastic)"),
            "4 0 0 Grass 1.0000 0.0000",
        ),
    ];
    for (calls, studio) in cases {
        let out = world.run(&format!("wipe() {calls} row()"));
        assert_eq!(out, lines(studio), "{calls}");
    }
    // Studio's: rock turned to sand only within the region, and air turned to water.
    let out = world.run(
        r#"wipe()
        t:FillBlock(CFrame.new(14, 2, 2), Vector3.new(12, 4, 4), Rk)
        t:FillBlock(CFrame.new(22, 2, 2), Vector3.new(4, 4, 4), G)
        t:ReplaceMaterial(Region3.new(Vector3.new(12, 0, 0), Vector3.new(24, 4, 4)), 4, Rk, Enum.Material.Sand)
        t:ReplaceMaterial(Region3.new(Vector3.new(4, 0, 0), Vector3.new(28, 4, 4)), 4, A, W)
        show(Vector3.new(4, 0, 0), Vector3.new(28, 4, 4))"#,
    );
    assert_eq!(
        out,
        [
            "0 0 0 Air 0.0000 1.0000",
            "1 0 0 Rock 1.0000 0.0000",
            "2 0 0 Sand 1.0000 0.0000",
            "3 0 0 Sand 1.0000 0.0000",
            "4 0 0 Grass 1.0000 0.0000",
            "5 0 0 Air 0.0000 1.0000",
        ]
    );
}

#[test]
fn cells_and_the_world_convert_as_in_studio() {
    let world = World::new();
    // Studio's.
    let out = world.run(
        r#"
        print(t:WorldToCell(Vector3.new(1.9, 2.1, -1)), typeof(t:WorldToCell(Vector3.one)))
        print(t:WorldToCell(Vector3.new(4, 8, -4)), t:WorldToCell(Vector3.new(3.99, 8.01, -4.01)))
        print(t:CellCenterToWorld(1, 2, -1), t:CellCornerToWorld(1, 2, -1))
        print(t:CellCenterToWorld(1.5, 2.7, -1.2), t:CellCornerToWorld(1.5, 2.7, -1.2))
        "#,
    );
    assert_eq!(
        out,
        [
            "0, 0, -1 Vector3",
            "1, 2, -1 0, 2, -2",
            "6, 10, -2 4, 8, -4",
            "10, 14, -2 8, 12, -4",
        ]
    );
    // Studio's, beside a full voxel of rock at (4, 0, 0), which runs 16 to 20 along X
    // and 0 to 4 up.
    let out = world.run(
        r#"wipe() cube(4, Rk)
        for _, p in {Vector3.new(18, 4, 2), Vector3.new(18, 5, 2), Vector3.new(18, 3, 2), Vector3.new(18, 7, 2),
            Vector3.new(18, 10, 2), Vector3.new(18, 1, 2), Vector3.new(20.5, 2, 2), Vector3.new(19.5, 2, 2)} do
            print(t:WorldToCellPreferSolid(p), t:WorldToCellPreferEmpty(p))
        end"#,
    );
    assert_eq!(
        out,
        [
            "4, 0, 0 4, 1, 0",
            "4, 0, 0 4, 1, 0",
            "4, 0, 0 4, 1, 0",
            "4, 0, 0 4, 1, 0",
            "4, 2, 0 4, 2, 0",
            "4, 0, 0 4, -1, 0",
            "4, 0, 0 5, 0, 0",
            "4, 0, 0 5, 0, 0",
        ]
    );
}

#[test]
fn extents_counts_colours_and_values() {
    let world = World::new();
    let out = world.run(
        r#"wipe()
        print(t.MaxExtents.Min, t.MaxExtents.Max, typeof(t.MaxExtents))
        print(t:CountCells())
        cube(2, Rk) cube(4, W) t:FillBlock(CFrame.new(30, 2, 2), Vector3.new(4, 4, 4), G)
        print(t:CountCells())
        local rock = t:GetMaterialColor(Rk)
        t:SetMaterialColor(G, Color3.fromRGB(10, 20, 30))
        print(t:GetMaterialColor(G), t:GetMaterialColor(Rk) == rock)
        local r = Region3.new(Vector3.new(441, -201, 402), Vector3.new(449, 204, 404))
        print(r)
        print(r:ExpandToGrid(4).CFrame.Position, r:ExpandToGrid(4).Size)
        print(r:ExpandToGrid(3).CFrame.Position, r:ExpandToGrid(3).Size)
        print(Vector3int16.new(1.7, -2.7, 3), Region3int16.new(Vector3int16.new(1, 2, 3), Vector3int16.new(4, 5, 6)))
        print(Vector3int16.new(1, 2, 3) == Vector3int16.new(1, 2, 3), Vector3int16.new(1, 2, 3).Y)
        print(Region3.new(Vector3.new(4, 4, 4), Vector3.new(0, 0, 0)).Size)
        "#,
    );
    // Studio's but for the counts and the colours.
    assert_eq!(
        out,
        [
            "-32000, -32000, -32000 32000, 32000, 32000 Region3int16",
            "0",
            "2",
            "0.039215688, 0.078431375, 0.11764706 true",
            "445, 1.5, 403, 1, 0, 0, 0, 1, 0, 0, 0, 1; 8, 405, 2",
            "446, 0, 402 12, 408, 4",
            "445.5, 1.5, 403.5 9, 405, 3",
            "1, -2, 3 1, 2, 3; 4, 5, 6",
            "true 2",
            "-4, -4, -4",
        ]
    );
    // The colour is written to the property, where drawing reads it.
    let held = world
        .model
        .borrow()
        .get(world.terrain, "MaterialColors")
        .unwrap();
    assert_eq!(held.type_name(), "MaterialColors");
}

#[test]
fn a_write_changes_the_grid_and_leaves_smooth_grid_alone() {
    let world = World::new();
    let live = world.live();
    let smooth = || {
        world
            .model
            .borrow()
            .get(world.terrain, "SmoothGrid")
            .unwrap()
    };
    let held = smooth();
    let before = live.borrow().grid().revision();
    world.run("cube(4, Rk)");
    let changed: Vec<[i32; 3]> = live.borrow().grid().changed_since(before).collect();
    assert_eq!(changed, [[0, 0, 0]]);
    let rock = Material::from_name("Rock").unwrap();
    assert_eq!(live.borrow().grid().voxel([4, 0, 0]), Voxel::full(rock));
    assert_eq!(smooth(), held);

    // Each method that writes is seen.
    for write in [
        "t:FillBall(Vector3.new(18, 2, 2), 3, G)",
        "t:FillCylinder(C, 4, 4, Rk)",
        "t:FillWedge(C, Vector3.new(8, 8, 8), Rk)",
        "t:FillRegion(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, W)",
        "t:ReplaceMaterial(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, W, Rk)",
        "t:WriteVoxels(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, {{{G}}}, {{{.5}}})",
        "t:WriteVoxelChannels(Region3.new(Vector3.new(16, 0, 0), Vector3.new(20, 4, 4)), 4, {SolidOccupancy = {{{1}}}})",
        "t:Clear()",
    ] {
        let before = live.borrow().grid().revision();
        world.run(write);
        let changed = live.borrow().grid().changed_since(before).count();
        assert!(changed > 0, "{write}");
    }
    assert!(live.borrow().grid().is_empty());
}

#[test]
fn large_fills_reads_and_writes_finish_quickly() {
    let world = World::new();
    // A block of 64 chunks fills their insides whole; reading and writing a region of
    // a quarter of a million voxels each go once over it.
    let out = world.run(
        r#"
        t:FillBlock(CFrame.new(256, 256, 256), Vector3.new(512, 512, 512), Rk)
        print(t:CountCells())
        local r = Region3.new(Vector3.new(0, 0, 0), Vector3.new(256, 256, 256))
        local m, o = t:ReadVoxels(r, 4)
        for x = 1, 64 do for y = 1, 64 do for z = 1, 64 do o[x][y][z] = 0.5 end end end
        t:WriteVoxels(r, 4, m, o)
        local m2, o2 = t:ReadVoxels(r, 4)
        print(m2.Size, m2[64][64][64].Name, o2[1][1][1])
        t:FillBall(Vector3.new(256, 256, 256), 100, A)
        print(t:CountCells() < 2097152)
        "#,
    );
    assert_eq!(out, ["2097152", "64, 64, 64 Rock 0.5", "true"]);
}

/// Prints what `GetMaterialSlot` gives, colours as bytes.
const SLOT_PRELUDE: &str = r#"
local function slot(i)
    local base, variant, c = t:GetMaterialSlot(i)
    if base == nil then print(i, "nil") return end
    print(i, base.Name, "'" .. variant .. "'", math.floor(c.R * 255 + 0.5), math.floor(c.G * 255 + 0.5), math.floor(c.B * 255 + 0.5))
end
local function err(f) local ok, e = pcall(f) print(ok, (string.gsub(tostring(e), "^[^:]*:%d+: ", ""))) end
"#;

#[test]
fn material_slots_are_set_read_and_freed_as_in_studio() {
    let world = World::new();
    let out = world.run(&format!(
        r#"{SLOT_PRELUDE}
        slot(0) slot(1) slot(2) slot(22) slot(23) slot(2.4) slot(2.5) slot("3")
        err(function() t:GetMaterialSlot(64) end)
        err(function() t:GetMaterialSlot(-1) end)
        local c = Color3.fromRGB(190, 90, 60)
        err(function() t:SetMaterialSlot(0, Rk, "", c) end)
        err(function() t:SetMaterialSlot(64, Rk, "", c) end)
        err(function() t:SetMaterialSlot(40, A, "", c) end)
        err(function() t:SetMaterialSlot(40, W, "", c) end)
        err(function() t:SetMaterialSlot(40, Enum.Material.Plastic, "", c) end)
        err(function() t:SetMaterialSlot(40, Rk, "Nope", c) end)
        err(function() t:SetMaterialSlot(40, Rk, nil, c) end)
        err(function() t:SetMaterialSlot(40, Rk, "", nil) end)
        err(function() t:ResetMaterialSlot(1) end)
        err(function() t:ResetMaterialSlot(64) end)
        slot(40)
        t:SetMaterialSlot(40, Rk, "", c) slot(40)
        t:SetMaterialSlot(40, "Sand", "", c) slot(40)
        t:SetMaterialSlot(40.6, 896, "", Color3.new(2, -1, 0.5)) slot(41)
        t:ResetMaterialSlot(41) slot(41)
        t:ResetMaterialSlot(50) slot(50)
        "#
    ));
    // Studio's.
    assert_eq!(
        out,
        [
            "0 Air '' 0 0 0",
            "1 Water '' 0 0 0",
            "2 Grass '' 111 126 62",
            "22 Pavement '' 143 144 135",
            "23 nil",
            "2.4 Grass '' 111 126 62",
            "2.5 Slate '' 88 89 86",
            "3 Slate '' 88 89 86",
            "false slotIndex is out of range",
            "false slotIndex is out of range",
            "false Air and water slots cannot be set",
            "false slotIndex is out of range",
            "false Custom air and water slots cannot be set",
            "false Custom air and water slots cannot be set",
            "false baseMaterial is not a terrain material",
            "false MaterialVariant 'Nope' not found for the specified base material",
            "false Argument 3 missing or nil",
            "false Argument 4 missing or nil",
            "false Air and water slots cannot be reset",
            "false slotIndex is out of range",
            "40 nil",
            "40 Rock '' 190 90 60",
            "40 Sand '' 190 90 60",
            "41 Rock '' 255 0 128",
            "41 nil",
            "50 nil",
        ]
    );
    // The slots are written to `Materials`, as a place stores them: 21 defaults, 40
    // and the freed 41.
    let held = world
        .model
        .borrow()
        .get(world.terrain, "Materials")
        .unwrap();
    let Value::Bytes(bytes) = held else {
        panic!("Materials is not bytes");
    };
    let slots = placewright_terrain::Slots::decode(&bytes).unwrap();
    assert_eq!(slots.look(40).unwrap().color, [190, 90, 60]);
    assert_eq!(slots.slot(41), &placewright_terrain::Slot::Freed);
    assert_eq!(bytes[4], 23);
}

#[test]
fn the_slot_index_channel_paints_custom_slots() {
    let world = World::new();
    let r = "Region3.new(Vector3.new(0, 0, 0), Vector3.new(12, 4, 4))";
    let out = world.run(&format!(
        r#"{SLOT_PRELUDE}
        local r = {r}
        local function arr(a, b, c) return {{{{{{a}}}}, {{{{b}}}}, {{{{c}}}}}} end
        local function dump()
            local ch = t:ReadVoxelChannels(r, 4, {{"SolidMaterial", "SolidMaterialIndex", "SolidOccupancy", "LiquidOccupancy"}})
            local m = t:ReadVoxels(r, 4)
            for x = 1, 3 do
                print(x, ch.SolidMaterial[x][1][1].Name, ch.SolidMaterialIndex[x][1][1], string.format("%.4f %.4f", ch.SolidOccupancy[x][1][1], ch.LiquidOccupancy[x][1][1]), m[x][1][1].Name)
            end
        end
        t:SetMaterialSlot(40, Rk, "", Color3.fromRGB(190, 90, 60))
        t:SetMaterialSlot(41, Rk, "", Color3.fromRGB(190, 90, 60))
        t:ResetMaterialSlot(41)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(64, 40, 40)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(-1, 40, 40)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(256, 40, 40)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr("x", 40, 40)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(true, 40, 40)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(8, 30, 70)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(8, 70, 30)}}) end)
        err(function() t:WriteVoxelChannels(r, 4, {{SolidMaterial = arr(Rk, Rk, Rk), SolidMaterialIndex = arr(40, 40, 40)}}) end)
        dump()
        t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(40.5, "41", 9.7), SolidOccupancy = arr(1, 1, 1)}})
        dump()
        t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(40, 8, 2), SolidOccupancy = arr(1, 0.5, 1)}})
        dump()
        t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(8, 40, 0)}})
        dump()
        t:WriteVoxelChannels(r, 4, {{SolidMaterialIndex = arr(1, 1, 40), SolidOccupancy = arr(1, 0.5, 1)}})
        dump()
        t:ReplaceMaterial(r, 4, G, Enum.Material.Basalt)
        dump()
        "#
    ));
    // Studio's.
    assert_eq!(
        out,
        [
            "false Out-of-bounds slot index can not be written",
            "false SolidMaterialIndex value -1 out of range [0, 255]",
            "false SolidMaterialIndex value 256 out of range [0, 255]",
            "false SolidMaterialIndex value must be a number, got string",
            "false SolidMaterialIndex value must be a number, got boolean",
            "false Empty slot can not be written",
            "false Out-of-bounds slot index can not be written",
            "false Cannot specify both SolidMaterial and SolidMaterialIndex in the same write",
            "1 Air 0 0.0000 0.0000 Air",
            "2 Air 0 0.0000 0.0000 Air",
            "3 Air 0 0.0000 0.0000 Air",
            "1 Grass 40 1.0000 0.0000 Grass",
            "2 Grass 41 1.0000 0.0000 Grass",
            "3 Glacier 9 1.0000 0.0000 Glacier",
            "1 Grass 40 1.0000 0.0000 Grass",
            "2 Rock 8 0.4980 0.0000 Rock",
            "3 Grass 2 1.0000 0.0000 Grass",
            "1 Rock 8 1.0000 0.0000 Rock",
            "2 Grass 40 0.4980 0.0000 Grass",
            "3 Air 0 0.0000 0.0000 Air",
            "1 Air 0 0.0000 1.0000 Water",
            "2 Air 0 0.0000 0.4980 Water",
            "3 Grass 40 1.0000 0.0000 Grass",
            "1 Air 0 0.0000 1.0000 Water",
            "2 Air 0 0.0000 0.4980 Water",
            "3 Grass 40 1.0000 0.0000 Grass",
        ]
    );
    // A ray, or a character standing there, finds a custom slot's base material.
    let live = world.live();
    let live = live.borrow();
    assert_eq!(
        live.grid().material_near([10.0, 2.0, 2.0]),
        Material::from_name("Rock").unwrap()
    );
}

#[test]
fn material_service_overrides_and_finds_variants() {
    let world = World::new();
    let out = world.run(&format!(
        r#"{SLOT_PRELUDE}
        local ms = game:GetService("MaterialService")
        print(ms:GetBaseMaterialOverride(Rk), ms:GetBaseMaterialOverride(G), ms:GetBaseMaterialOverride(Enum.Material.Plastic))
        err(function() ms:GetBaseMaterialOverride(Enum.Material.Neon) end)
        err(function() ms:SetBaseMaterialOverride(W, "x") end)
        ms:SetBaseMaterialOverride(Rk, "Nope")
        print(ms:GetBaseMaterialOverride(Rk))
        print(ms:GetMaterialVariant(Rk, "Mossy"))
        local v = Instance.new("MaterialVariant")
        v.Name = "Mossy"
        v.BaseMaterial = Rk
        v.Parent = ms
        print(ms:GetMaterialVariant(Rk, "Mossy") == v, ms:GetMaterialVariant(G, "Mossy"))
        t:SetMaterialSlot(30, Rk, "Mossy", Color3.fromRGB(1, 2, 3))
        slot(30)
        err(function() t:SetMaterialSlot(31, G, "Mossy", Color3.new()) end)
        "#
    ));
    // Studio's.
    assert_eq!(
        out,
        [
            "Rock Grass Plastic",
            "false GetBaseMaterialOverride failed: Material 'Neon' is not supported.",
            "false SetBaseMaterialOverride failed: Material 'Water' is not supported.",
            "Nope",
            "nil",
            "true nil",
            "30 Rock 'Mossy' 1 2 3",
            "false MaterialVariant 'Mossy' not found for the specified base material",
        ]
    );
}

#[test]
fn set_material_color_restyles_the_default_slot() {
    let world = World::new();
    let out = world.run(&format!(
        r#"{SLOT_PRELUDE}
        t:SetMaterialColor(Rk, Color3.fromRGB(10, 20, 30))
        slot(8)
        "#
    ));
    assert_eq!(out, ["8 Rock '' 10 20 30"]);
}
