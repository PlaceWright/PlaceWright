//! The work spread over frames, and what the frames of play are summed up as.

use std::time::Duration;

use crate::dev::timings::{Timings, PLAYING};
use crate::session::work::Work;

/// The kinds of work spread over frames take turns at a frame's budget, skipping
/// those with none; a later kind has what is left once the one whose turn it is is
/// done, and an earlier one never has it.
#[test]
fn the_work_spread_over_frames_takes_turns() {
    let every = |_: Work| true;
    let mut turn = Work::Graphics;
    let mut turns = Vec::new();
    for _ in 0..4 {
        turn = turn.next(every).unwrap();
        turns.push(turn);
    }
    assert!(turns == [Work::Body, Work::Mesh, Work::Images, Work::Graphics]);
    // Only the mesh has work: it has every turn.
    let mesh = |work: Work| work == Work::Mesh;
    assert!(Work::Body.next(mesh) == Some(Work::Mesh));
    assert!(Work::Mesh.next(mesh) == Some(Work::Mesh));
    assert!(Work::Images.next(|_| false).is_none());
    // In the body's turn, with the body done, the mesh and the images may work.
    let done = |work: Work| work != Work::Body;
    assert!(Work::may(Work::Mesh, Some(Work::Body), done));
    assert!(Work::may(Work::Images, Some(Work::Body), done));
    // With the body not done, neither may; nor may the body in the images' turn.
    assert!(!Work::may(Work::Mesh, Some(Work::Body), every));
    assert!(!Work::may(Work::Body, Some(Work::Images), |work| work != Work::Images));
    // With no one's turn, all may.
    assert!(Work::may(Work::Body, None, every));
}

/// The frames of play are summed up by part, a frame without a part counting none of
/// it, and the frames before play are left out.
#[test]
fn the_frames_of_play_are_summed_up_by_part() {
    let ms = Duration::from_millis;
    let mut timings = Timings::new(true);
    timings.part("draw", || ());
    timings.frame(ms(500), "loading");
    assert!(timings.summary().is_empty());
    for n in 1..=20u64 {
        timings.part("client", || ());
        if n % 2 == 0 {
            // Its share is put in by hand below, through the frame's length.
            timings.part("graphics", || ());
        }
        timings.frame(ms(n), PLAYING);
    }
    let summary = timings.summary();
    assert!(
        summary[0].starts_with("over 20 frames of play"),
        "{summary:?}"
    );
    // 1 to 20 ms: a mean of 10.5, a median of 10, a 95th percentile of 19, 20 the worst.
    let frame: Vec<&str> = summary[1].split_whitespace().collect();
    assert_eq!(frame, ["frame", "10.50", "10.00", "19.00", "20.00"]);
    let names: Vec<&str> = summary[2..]
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(names, ["client", "graphics"]);
}
