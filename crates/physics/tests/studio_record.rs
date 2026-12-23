//! Our physics against Studio's record of the physics places: each station is
//! played for the 20 seconds Studio played it, and each loose part is held to
//! Studio's for as long as Studio's own recordings agree about it. Parts that
//! Studio's own broken behaviour reaches are held to nothing; station 23 is all
//! such parts and has no test.
//!
//! A station's test names the share of its parts that must match. The shares are
//! what we reach now, less a little, so that physics cannot drift further from
//! Studio unnoticed; `.claude/docs/physics-places.md` says why each low one is low.
#![allow(clippy::disallowed_methods)] // The tests read the fixtures; the crate does not.

mod studio;

/// A test that plays one station and fails if fewer than `$share` percent of the
/// parts Studio agrees about match.
macro_rules! station {
    ($($test:ident: $file:literal, $share:literal;)*) => {$(
        #[test]
        fn $test() {
            let (matching, of) = studio::run($file).score();
            let share = 100.0 * matching as f64 / of.max(1) as f64;
            println!("{}: {matching} of {of} parts match, {share:.0}%", $file);
            assert!(
                share >= f64::from($share),
                "{}: {matching} of {of} parts match Studio, {share:.0}%, below {}%",
                $file,
                $share
            );
        }
    )*};
}

station! {
    drop_by_material: "01-drop-by-material", 87;
    drop_onto_the_same_material: "02-drop-onto-the-same-material", 90;
    drop_heights_and_sizes: "03-drop-heights-and-sizes", 90;
    elasticity: "04-elasticity", 98;
    elasticity_weight: "05-elasticity-weight", 98;
    density: "06-density", 78;
    friction_against_slope: "07-friction-against-slope", 94;
    friction_weight: "08-friction-weight", 91;
    shapes_down_slopes: "09-shapes-down-slopes", 89;
    shapes_down_wedge_ramps: "10-shapes-down-wedge-ramps", 79;
    rolling_by_material: "11-rolling-by-material", 70;
    rolling_by_friction: "12-rolling-by-friction", 55;
    roll_into_a_block: "13-roll-into-a-block", 93;
    material_on_material: "14-material-on-material", 97;
    stacks: "15-stacks", 95;
    tipping_and_overhang: "16-tipping-and-overhang", 93;
    drop_orientation: "17-drop-orientation", 77;
    scale_and_odd_sizes: "18-scale-and-odd-sizes", 79;
    launches: "19-launches", 76;
    slide_to_a_stop: "20-slide-to-a-stop", 88;
    spin: "21-spin", 86;
    collisions: "22-collisions", 30;
    conveyors_and_turntables: "24-conveyors-and-turntables", 14;
    dominoes: "25-dominoes", 59;
    seesaws: "26-seesaws", 90;
    piles_and_a_pegboard: "27-piles-and-a-pegboard", 98;
    stairs: "28-stairs", 90;
    half_pipes: "29-half-pipes", 98;
    welded_assemblies: "30-welded-assemblies", 70;
    flags_and_odd_starts: "31-flags-and-odd-starts", 66;
    constraints: "32-constraints", 93;
}

/// Prints every station's score. With `STATION` set to the start of a file name it
/// prints each part of those stations too, and with `PART` set to a part's path, where
/// Studio and we have that part through the run.
#[test]
#[ignore = "a report, not a check: run with --ignored --nocapture"]
fn report() {
    let only = std::env::var("STATION").ok();
    let mut names: Vec<String> =
        std::fs::read_dir(placewright_testkit::places::path("03-physics/record"))
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .replace(".csv", "")
            })
            .collect();
    names.sort();
    for name in names {
        if only
            .as_ref()
            .is_some_and(|only| !name.starts_with(only.as_str()))
        {
            continue;
        }
        let run = studio::run(&name);
        let (matching, of) = run.score();
        let seconds: f64 = (0..run.names.len()).map(|part| run.matched(part)).sum();
        let agreed: f64 = run.agreed.iter().sum();
        println!(
            "{name}: {matching} of {of} parts match ({:.0}%); {seconds:.0} of {agreed:.0} part-seconds",
            100.0 * matching as f64 / of.max(1) as f64,
        );
        if let Ok(wanted) = std::env::var("PART") {
            for part in (0..run.names.len()).filter(|part| run.names[*part] == wanted) {
                for at in (0..run.times.len()).step_by(2) {
                    println!(
                        "  {:.2}: studio {:.2?} ours {:.2?}",
                        run.times[at], run.studio[part][at], run.ours[part][at]
                    );
                }
            }
            continue;
        }
        if only.is_some() {
            let mut rows: Vec<(&str, f64, f64)> = (0..run.names.len())
                .map(|part| {
                    (
                        run.names[part].as_str(),
                        run.matched(part),
                        run.agreed[part],
                    )
                })
                .collect();
            rows.sort_by(|a, b| a.0.cmp(b.0));
            for (part, matched, agreed) in rows {
                let mark = if matched < agreed { "  <<<" } else { "" };
                println!("  {part}: matched {matched:.2} of {agreed:.2}{mark}");
            }
        }
    }
}
