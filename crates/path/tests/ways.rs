//! Ways through worlds of boxes.

use std::rc::Rc;

use placewright_path::{
    Action, Agent, Builder, Climb, Costs, Found, Frame, Link, Outcome, Region, Request, Search,
    Source, World,
};

#[derive(Default, Clone)]
struct Boxes {
    blocks: Vec<(Frame, [f32; 3], &'static str)>,
    water: Vec<[[f32; 3]; 3]>,
    regions: Vec<Region>,
    climbs: Vec<Climb>,
    links: Vec<Link>,
}

impl Source for Boxes {
    fn gather(&mut self, into: &mut Builder<'_>) -> u32 {
        for (frame, size, material) in &self.blocks {
            let area = into.areas.number(material, &[]);
            into.block(frame, *size, area);
        }
        for triangle in &self.water {
            into.water(triangle);
        }
        for region in &self.regions {
            into.region(region.clone());
        }
        0
    }
}

impl Boxes {
    /// A floor 200 studs wide with its top at zero.
    fn floor() -> Boxes {
        let mut boxes = Boxes::default();
        boxes.block([0.0, -1.0, 0.0], [200.0, 2.0, 200.0]);
        boxes
    }

    fn block(&mut self, middle: [f32; 3], size: [f32; 3]) {
        self.blocks.push((Frame::at(middle), size, "Plastic"));
    }

    fn turned(&mut self, middle: [f32; 3], size: [f32; 3], axis: usize, degrees: f32) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut frame = Frame::at(middle);
        frame.axes[a][a] = cos;
        frame.axes[a][b] = sin;
        frame.axes[b][a] = -sin;
        frame.axes[b][b] = cos;
        self.blocks.push((frame, size, "Plastic"));
    }

    fn request(&self, start: [f32; 3], goal: [f32; 3]) -> Request {
        Request {
            agent: Agent::default(),
            costs: Costs::default(),
            spacing: 4.0,
            start,
            goal,
            links: self.links.clone().into(),
            climbs: Climb::stack(self.climbs.clone()).into(),
        }
    }

    fn find(&self, request: Request) -> Found {
        let mut work = i64::MAX;
        let mut search = Search::new(request);
        search
            .go_on(&mut World::default(), &mut self.clone(), &mut work)
            .expect("it ends")
    }

    fn way(&self, start: [f32; 3], goal: [f32; 3]) -> Found {
        self.find(self.request(start, goal))
    }

    fn way_of(&self, start: [f32; 3], goal: [f32; 3], agent: Agent) -> Found {
        let mut request = self.request(start, goal);
        request.agent = agent;
        self.find(request)
    }
}

fn agent(radius: f32) -> Agent {
    Agent {
        radius,
        ..Agent::default()
    }
}

const GROUNDED: Agent = Agent {
    radius: 2.0,
    height: 5.0,
    jumps: false,
    climbs: false,
};

const CLIMBER: Agent = Agent {
    climbs: true,
    ..GROUNDED
};

fn long(found: &Found) -> f32 {
    let far = |pair: &[placewright_path::Waypoint]| {
        let [a, b] = [&pair[0], &pair[1]].map(|point| point.position);
        (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f32>().sqrt()
    };
    found.points.windows(2).map(far).sum()
}

fn labels(found: &Found) -> Vec<&str> {
    found.points.iter().map(|point| &*point.label).collect()
}

fn has(found: &Found, action: Action) -> bool {
    found.points.iter().any(|point| point.action == action)
}

/// The least distance along the ground from the way to a box seen from above.
fn clears(found: &Found, low: [f32; 2], high: [f32; 2]) -> f32 {
    let mut least = f32::MAX;
    for pair in found.points.windows(2) {
        let [a, b] = [&pair[0], &pair[1]].map(|point| point.position);
        for n in 0..=50 {
            let at = [0, 2].map(|k| a[k] + (b[k] - a[k]) * n as f32 / 50.0);
            let off = [0, 1].map(|k| (low[k] - at[k]).max(at[k] - high[k]).max(0.0));
            least = least.min(off[0].hypot(off[1]));
        }
    }
    least
}

#[test]
fn an_open_floor_is_crossed_straight_with_points_four_studs_apart() {
    let found = Boxes::floor().way([0.3, 3.0, 0.2], [20.3, 0.0, 10.2]);
    assert_eq!(found.outcome, Outcome::Found);
    let straight = 20f32.hypot(10.0);
    assert!((long(&found) - straight).abs() < 0.1, "{found:?}");
    assert_eq!(found.points[0].position, [0.3, 0.0, 0.2]);
    assert_eq!(found.points.last().unwrap().position, [20.3, 0.0, 10.2]);
    assert_eq!(found.points.len(), 1 + (straight / 4.0).ceil() as usize);
    assert_eq!(found.legs.len(), found.points.len() - 1);
}

#[test]
fn without_spacing_there_are_only_corners() {
    let mut boxes = Boxes::floor();
    boxes.block([20.0, 5.0, 0.0], [2.0, 10.0, 30.0]);
    let mut request = boxes.request([0.5, 0.0, 0.5], [40.5, 0.0, 0.5]);
    request.spacing = f32::INFINITY;
    let found = boxes.find(request);
    assert!((4..=5).contains(&found.points.len()), "{found:?}");
}

#[test]
fn a_wall_is_gone_round_with_room_to_spare() {
    let mut boxes = Boxes::floor();
    boxes.block([20.0, 5.0, 0.0], [2.0, 10.0, 30.0]);
    let found = boxes.way([0.5, 0.0, 0.5], [40.5, 0.0, 0.5]);
    assert_eq!(found.outcome, Outcome::Found);
    assert!(clears(&found, [19.0, -15.0], [21.0, 15.0]) >= 1.2);
    assert!(long(&found) < 54.0, "{}", long(&found));
}

#[test]
fn a_doorway_is_passed_only_by_who_fits() {
    // Four studs wide, wherever on the grid and however turned.
    let places = [0.0, 0.1, 0.25, 0.5, 0.7];
    let turns = [0.0, 10.0, 30.0, 45.0, 72.0];
    let all = places
        .iter()
        .flat_map(|offset| turns.map(|degrees| (*offset, degrees)));
    for (offset, degrees) in all {
        let mut boxes = Boxes::floor();
        let (sin, cos) = f32::to_radians(degrees).sin_cos();
        for side in [-1.0, 1.0] {
            let off = side * 52.0;
            let at = [off * sin + offset, 5.0, off * cos + offset];
            boxes.turned(at, [1.0, 10.0, 100.0], 1, degrees);
        }
        // From one side of the wall to the other.
        let (from, to) = (
            [-20.0 * cos, 0.0, 20.0 * sin],
            [20.0 * cos, 0.0, -20.0 * sin],
        );
        let ways = [2.0, 3.0].map(|radius| {
            let agent = Agent { radius, ..GROUNDED };
            boxes.way_of(from, to, agent)
        });
        assert_eq!(ways[0].outcome, Outcome::Found, "{offset} {degrees}");
        assert!(long(&ways[0]) < 45.0, "{offset} {degrees}");
        assert!(
            ways[1].outcome == Outcome::None || long(&ways[1]) > 100.0,
            "{offset} {degrees}"
        );
        // Nor does one who can jump jump through it.
        let wide = boxes.way_of(from, to, agent(3.0));
        assert!(wide.outcome == Outcome::None || long(&wide) > 100.0);
    }
}

#[test]
fn a_low_door_is_too_low_for_a_tall_agent() {
    let mut boxes = Boxes::floor();
    boxes.block([0.0, 10.0, 0.0], [1.0, 8.0, 200.0]);
    let tall = |height| Agent { height, ..GROUNDED };
    let way = |height| boxes.way_of([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0], tall(height));
    assert_eq!(way(5.0).outcome, Outcome::Found);
    assert_eq!(way(7.0).outcome, Outcome::None);
}

#[test]
fn a_maze_is_found_through() {
    let mut boxes = Boxes::floor();
    for (n, x) in (-40..=40).step_by(10).enumerate() {
        let side = if n % 2 == 0 { 6.0 } else { -6.0 };
        boxes.block([x as f32, 5.0, side], [1.0, 10.0, 88.0]);
    }
    for z in [-50.0, 50.0] {
        boxes.block([0.0, 5.0, z], [200.0, 10.0, 1.0]);
    }
    let found = boxes.way([-46.0, 0.0, 0.0], [46.0, 0.0, 0.0]);
    assert_eq!(found.outcome, Outcome::Found);
    assert!(long(&found) > 600.0, "{}", long(&found));
}

#[test]
fn stairs_and_kerbs_are_walked_and_a_ledge_is_jumped() {
    let mut stairs = Boxes::floor();
    for n in 0..10 {
        let top = (n + 1) as f32;
        stairs.block([10.5 + n as f32, top / 2.0, 0.0], [1.0, top, 12.0]);
    }
    stairs.block([30.0, 5.0, 0.0], [19.0, 10.0, 12.0]);
    let found = stairs.way_of([0.0, 0.0, 0.0], [30.0, 10.0, 0.0], GROUNDED);
    assert_eq!(found.outcome, Outcome::Found);
    assert!((found.points.last().unwrap().position[1] - 10.0).abs() < 0.01);

    let mut ledge = Boxes::floor();
    ledge.block([30.0, 2.5, 0.0], [20.0, 5.0, 20.0]);
    let up = ledge.way([0.0, 0.0, 0.0], [30.0, 5.0, 0.0]);
    let jump = up.points.iter().find(|p| p.action == Action::Jump).unwrap();
    assert_eq!((&*jump.label, jump.position[1]), ("Jump", 5.0));
    let down = ledge.way([30.0, 5.0, 0.0], [0.0, 0.0, 0.0]);
    assert!(has(&down, Action::Jump));
    let none = ledge.way_of([0.0, 0.0, 0.0], [30.0, 5.0, 0.0], GROUNDED);
    assert_eq!(none.outcome, Outcome::None);
    assert!(none.points.is_empty());
    // One too high to jump.
    ledge.block([30.0, 6.0, 0.0], [20.0, 12.0, 20.0]);
    let none = ledge.way([0.0, 0.0, 0.0], [30.0, 12.0, 0.0]);
    assert_eq!(none.outcome, Outcome::None);
}

#[test]
fn a_gap_is_jumped_if_it_is_narrow() {
    let across = |gap: f32| {
        let mut boxes = Boxes::default();
        boxes.block([-20.0 - gap / 2.0, -1.0, 0.0], [40.0, 2.0, 20.0]);
        boxes.block([20.0 + gap / 2.0, -1.0, 0.0], [40.0, 2.0, 20.0]);
        boxes.way([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0])
    };
    assert!(has(&across(5.0), Action::Jump));
    assert_eq!(across(12.0).outcome, Outcome::None);
}

#[test]
fn a_low_wall_is_walked_round_if_that_is_short_and_else_jumped() {
    let over = |wide: f32| {
        let mut boxes = Boxes::floor();
        boxes.block([20.0, 1.5, 0.0], [1.0, 3.0, wide]);
        boxes.way([10.0, 0.0, 0.0], [30.0, 0.0, 0.0])
    };
    assert!(!has(&over(6.0), Action::Jump));
    assert!(has(&over(100.0), Action::Jump));
}

#[test]
fn a_slope_is_walked_unless_it_is_too_steep() {
    let up = |degrees: f32| {
        let mut boxes = Boxes::floor();
        let (sin, cos) = degrees.to_radians().sin_cos();
        let length = 20.0 / sin;
        // Its upper side goes from the floor at X 10 to a height of 20.
        let middle = [10.0 + cos * length / 2.0 + sin, 10.0 - cos, 0.0];
        boxes.turned(middle, [length, 2.0, 12.0], 2, degrees);
        let top = 10.0 + cos * length;
        boxes.block([top + 10.0, 19.0, 0.0], [20.0, 2.0, 12.0]);
        boxes.way_of([0.0, 0.0, 0.0], [top + 10.0, 20.0, 0.0], GROUNDED)
    };
    for degrees in [20.0, 45.0, 55.0] {
        assert_eq!(up(degrees).outcome, Outcome::Found, "{degrees}");
    }
    assert_eq!(up(65.0).outcome, Outcome::None);
}

#[test]
fn a_ridge_is_crossed() {
    let mut boxes = Boxes::floor();
    boxes.turned([0.0, 0.0, 0.0], [20.0, 20.0, 200.0], 2, 45.0);
    let found = boxes.way_of([-40.0, 0.0, 0.0], [40.0, 0.0, 0.0], GROUNDED);
    assert_eq!(found.outcome, Outcome::Found);
}

fn towers() -> Boxes {
    let mut boxes = Boxes::floor();
    boxes.block([30.0, 10.0, 0.0], [20.0, 20.0, 20.0]);
    for y in [5.0, 15.0] {
        boxes.block([19.0, y, 0.0], [2.0, 10.0, 2.0]);
        let truss = Climb::new(&Frame::at([19.0, y, 0.0]), [2.0, 10.0, 2.0]);
        boxes.climbs.push(truss);
    }
    boxes
}

#[test]
fn a_truss_is_climbed_by_who_can() {
    let boxes = towers();
    let up = boxes.way_of([0.0, 0.0, 0.0], [30.0, 20.0, 0.0], CLIMBER);
    assert_eq!(up.outcome, Outcome::Found);
    let climbed: Vec<f32> = up
        .points
        .iter()
        .filter(|point| &*point.label == "Climb")
        .map(|point| point.position[1])
        .collect();
    assert!(climbed.len() > 4 && climbed.windows(2).all(|y| y[0] <= y[1]));
    let down = boxes.way_of([30.0, 20.0, 0.0], [0.0, 0.0, 0.0], CLIMBER);
    assert!(labels(&down).contains(&"Climb"));
    let none = boxes.way_of([0.0, 0.0, 0.0], [30.0, 20.0, 0.0], GROUNDED);
    assert_eq!(none.outcome, Outcome::None);
}

#[test]
fn a_dear_floor_is_gone_round_and_one_without_end_not_crossed() {
    let mut boxes = Boxes::floor();
    let mud = Frame::at([20.0, 0.05, 0.0]);
    boxes.blocks.push((mud, [10.0, 0.1, 40.0], "Mud"));
    let with = |cost: f32, wide: f32| {
        let mut boxes = boxes.clone();
        boxes.blocks[1].1[2] = wide;
        let mut request = boxes.request([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
        request.costs.set("Mud", cost);
        request.agent = GROUNDED;
        boxes.find(request)
    };
    assert!(long(&with(1.0, 40.0)) < 40.5);
    assert!(long(&with(1.2, 40.0)) < 40.5);
    let round = with(20.0, 40.0);
    assert!(clears(&round, [15.0, -20.0], [25.0, 20.0]) < 1.5);
    assert!(long(&round) > 52.0, "{}", long(&round));
    // As a last resort.
    assert!(long(&with(20.0, 200.0)) < 40.5);
    assert_eq!(with(f32::INFINITY, 200.0).outcome, Outcome::None);
}

#[test]
fn water_is_swum_on_and_waded_in() {
    let pool = |deep: f32, cost: Option<f32>| {
        let mut boxes = Boxes::default();
        boxes.block([0.0, -deep - 1.0, 0.0], [30.0, 2.0, 100.0]);
        for side in [-1.0, 1.0] {
            boxes.block([side * 25.0, -5.0, 0.0], [20.0, 10.0, 100.0]);
        }
        let [a, b, c, d] =
            [[-15.0, -50.0], [15.0, -50.0], [15.0, 50.0], [-15.0, 50.0]].map(|[x, z]| [x, -0.5, z]);
        boxes.water = vec![[a, c, b], [a, d, c]];
        let mut request = boxes.request([-25.0, 0.0, 0.0], [25.0, 0.0, 0.0]);
        if let Some(cost) = cost {
            request.costs.set("Water", cost);
        }
        request.agent = GROUNDED;
        boxes.find(request)
    };
    let lowest = |found: &Found| {
        let all = found.points.iter().map(|point| point.position[1]);
        all.fold(f32::MAX, f32::min)
    };
    let swum = pool(9.0, None);
    assert_eq!((swum.outcome, lowest(&swum)), (Outcome::Found, -0.5));
    let waded = pool(1.5, None);
    assert_eq!((waded.outcome, lowest(&waded)), (Outcome::Found, -1.5));
    for deep in [1.5, 9.0] {
        assert_eq!(pool(deep, Some(f32::INFINITY)).outcome, Outcome::None);
    }
}

#[test]
fn a_region_is_named_and_another_passed_through() {
    let mut boxes = Boxes::floor();
    boxes.regions.push(Region {
        frame: Frame::at([20.0, 5.0, 0.0]),
        size: [10.0, 10.0, 40.0],
        label: Some("Danger".into()),
        passes: false,
    });
    let mut request = boxes.request([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
    let through = boxes.find(request.clone());
    assert!(labels(&through).contains(&"Danger") && long(&through) < 40.5);
    request.costs.set("Danger", f32::INFINITY);
    let round = boxes.find(request);
    assert!(clears(&round, [15.5, -19.5], [24.5, 19.5]) > 0.0);

    let mut door = Boxes::floor();
    door.block([20.0, 10.0, 0.0], [1.0, 20.0, 200.0]);
    let ends = ([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
    assert_eq!(door.way(ends.0, ends.1).outcome, Outcome::None);
    door.regions.push(Region {
        frame: Frame::at([20.0, 4.0, 0.0]),
        size: [2.0, 8.0, 5.0],
        label: None,
        passes: true,
    });
    assert_eq!(door.way(ends.0, ends.1).outcome, Outcome::Found);
}

#[test]
fn a_link_leads_over_a_chasm() {
    let mut boxes = Boxes::default();
    boxes.block([-30.0, -1.0, 0.0], [40.0, 2.0, 40.0]);
    boxes.block([50.0, -1.0, 0.0], [40.0, 2.0, 40.0]);
    boxes.links.push(Link {
        from: [-12.0, 1.0, 0.0],
        to: [32.0, 1.0, 0.0],
        label: Rc::from("UseBoat"),
        both_ways: false,
    });
    let (here, there) = ([-40.0, 0.0, 0.0], [60.0, 0.0, 0.0]);
    let found = boxes.way(here, there);
    let custom: Vec<_> = found
        .points
        .iter()
        .filter(|point| point.action == Action::Custom)
        .collect();
    assert_eq!(custom.len(), 1);
    assert_eq!(&*custom[0].label, "UseBoat");
    assert!((custom[0].position[0] - 32.0).abs() < 1.5);
    assert_eq!(boxes.way(there, here).outcome, Outcome::None);
    boxes.links[0].both_ways = true;
    assert_eq!(boxes.way(there, here).outcome, Outcome::Found);
    let mut dear = boxes.request(here, there);
    dear.costs.set("UseBoat", f32::INFINITY);
    assert_eq!(boxes.find(dear).outcome, Outcome::None);
}

#[test]
fn there_is_no_way_into_a_solid_or_too_far() {
    let mut boxes = Boxes::floor();
    boxes.block([20.0, 5.0, 0.0], [10.0, 10.0, 10.0]);
    let from = [0.0, 0.0, 0.0];
    for goal in [
        [20.0, 5.0, 0.0],
        [0.0, 60.0, 0.0],
        [300.0, 0.0, 0.0],
        [4000.0, 0.0, 0.0],
        [f32::NAN, 0.0, 0.0],
    ] {
        assert_eq!(boxes.way(from, goal).outcome, Outcome::None, "{goal:?}");
    }
}

#[test]
fn a_little_at_a_time_finds_the_same() {
    let mut boxes = Boxes::floor();
    boxes.block([20.0, 5.0, 0.0], [2.0, 10.0, 150.0]);
    let request = boxes.request([0.0, 0.0, 0.0], [60.0, 0.0, 0.0]);
    let whole = boxes.find(request.clone());
    let (mut world, mut search) = (World::default(), Search::new(request));
    let mut turns = 0;
    let found = loop {
        turns += 1;
        world.begin();
        if let Some(found) = search.go_on(&mut world, &mut boxes, &mut 500) {
            break found;
        }
    };
    assert!(turns > 5);
    assert_eq!(found, whole);
}

#[test]
fn a_way_is_closed_by_what_moves_into_it_and_opens_again() {
    let mut boxes = Boxes::floor();
    let request = boxes.request([0.5, 0.0, 0.5], [40.5, 0.0, 0.5]);
    let mut world = World::default();
    let found = Search::new(request)
        .go_on(&mut world, &mut boxes, &mut i64::MAX.clone())
        .unwrap();
    let open = |world: &mut World, boxes: &mut Boxes| -> Vec<bool> {
        let legs = found.legs.iter();
        legs.map(|leg| world.is_open(boxes, &Agent::default(), leg, &mut 0))
            .collect()
    };
    assert!(open(&mut world, &mut boxes).iter().all(|open| *open));
    boxes.block([22.0, 5.0, 0.0], [2.0, 10.0, 2.0]);
    let (low, high) = ([21.0, -1.0], [23.0, 1.0]);
    world.changed(low, high);
    let after = open(&mut world, &mut boxes);
    // Each leg is four studs long, so the block is in the sixth.
    assert!(!after[5] && after[0] && after[9], "{after:?}");
    assert!(found.legs[5].is_near(low, high, 2.0) && !found.legs[0].is_near(low, high, 2.0));
    boxes.blocks.pop();
    world.changed(low, high);
    assert!(open(&mut world, &mut boxes).iter().all(|open| *open));
}

#[test]
fn that_an_end_is_closed_off_is_soon_known_and_a_far_way_in_still_found() {
    let looked = |boxes: &Boxes, goal: [f32; 3]| {
        let mut search = Search::new(boxes.request([-90.0, 0.0, -90.0], goal));
        let mut work = i64::MAX;
        let found = search.go_on(&mut World::default(), &mut boxes.clone(), &mut work);
        (found.expect("it ends").outcome, search.looked())
    };
    // On a roof nobody jumps to, and in a closed room with walls thinner than a jump.
    let mut boxes = Boxes::floor();
    boxes.block([60.0, 10.0, 60.0], [30.0, 20.0, 30.0]);
    let closed = |boxes: &mut Boxes, door: f32| {
        for (x, z, wide, deep) in [
            (0.0, 10.0, 22.0, 2.0),
            (0.0, -10.0, 22.0, 2.0),
            (-10.0, 0.0, 2.0, 22.0),
        ] {
            boxes.block([x, 10.0, z], [wide, 20.0, deep]);
        }
        boxes.block([10.0, 10.0, door / 2.0], [2.0, 20.0, 22.0 - door]);
    };
    closed(&mut boxes, 0.0);
    for goal in [[60.0, 20.0, 60.0], [0.0, 0.0, 0.0]] {
        let (outcome, looked) = looked(&boxes, goal);
        assert_eq!(outcome, Outcome::None);
        assert!(looked <= 2000, "{looked}");
    }
    // The same room with a door on the far side.
    let mut boxes = Boxes::floor();
    closed(&mut boxes, 6.0);
    let (outcome, count) = looked(&boxes, [0.0, 0.0, 0.0]);
    assert_eq!(outcome, Outcome::Found);
    assert!(count > 2000, "{count}");
    // A roof that is come to only from a higher one, which stairs lead up to.
    let mut boxes = Boxes::floor();
    boxes.block([60.0, 10.0, 60.0], [20.0, 20.0, 20.0]);
    boxes.block([85.0, 14.0, 60.0], [20.0, 28.0, 20.0]);
    for n in 0..28 {
        let high = 28.0 - n as f32;
        boxes.block([85.0, high / 2.0, 49.0 - n as f32 * 2.0], [20.0, high, 2.0]);
    }
    let (outcome, _) = looked(&boxes, [60.0, 20.0, 60.0]);
    assert_eq!(outcome, Outcome::Found);
}
