//! What the frames of play are summed up as.

use std::time::Duration;

use crate::dev::timings::{Timings, PLAYING};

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
