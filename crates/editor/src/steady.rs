//! Evens out the mouse's movement where the system hands it over in clumps, as a busy machine
//! does: nothing for one picture and that of two for the next, which a turning camera shows
//! as stopping and leaping.
//!
//! What comes is shown over a stretch of time, and how long that is follows how unevenly the
//! mouse's reports have been coming: none at all while they come evenly, so that the camera
//! stays with the hand, and at the most three pictures of a usual display.

/// The longest stretch movement is shown over, in seconds.
const LONGEST: f32 = 0.05;

/// How unevenly reports come, as the difference between two pictures' over their mean: up to
/// here it is the usual, and so much more has the longest stretch.
const USUAL: f32 = 0.25;
const WORSE: f32 = 0.5;

/// Two pictures with fewer reports than this tell nothing: a slow mouse has few to divide.
const FEW: f32 = 8.0;

/// How much of what a picture tells is believed: a clump is answered soon, and forgotten
/// slowly, as another mostly follows.
const SOON: f32 = 0.3;
const SLOWLY: f32 = 0.04;

/// Movement still to be shown.
#[derive(Debug)]
struct Share {
    /// For each second.
    rate: [f32; 2],
    seconds: f32,
}

#[derive(Debug, Default)]
pub struct Steady {
    shares: Vec<Share>,
    uneven: f32,
    /// How many reports the last picture had.
    last: Option<f32>,
}

impl Steady {
    /// Takes the movement that came in `reports` since the last picture, `passed` seconds ago,
    /// and gives what this picture is to show.
    pub fn show(&mut self, movement: [f32; 2], reports: usize, passed: f32) -> [f32; 2] {
        self.hear(reports as f32);
        let worse = ((self.uneven - USUAL) / WORSE).clamp(0.0, 1.0);
        let seconds = worse * LONGEST;
        let mut shown = [0.0; 2];
        if seconds <= passed {
            shown = movement;
        } else if movement != [0.0; 2] {
            let rate = movement.map(|by| by / seconds);
            self.shares.push(Share { rate, seconds });
        }
        for share in &mut self.shares {
            let now = passed.min(share.seconds);
            share.seconds -= now;
            for (shown, rate) in shown.iter_mut().zip(share.rate) {
                *shown += rate * now;
            }
        }
        self.shares.retain(|share| share.seconds > 0.0);
        shown
    }

    fn hear(&mut self, reports: f32) {
        if let Some(last) = self.last.replace(reports) {
            let both = reports + last;
            if both > FEW {
                let uneven = 2.0 * (reports - last).abs() / both;
                let believed = if uneven > self.uneven { SOON } else { SLOWLY };
                self.uneven += (uneven - self.uneven) * believed;
            }
        }
    }

    /// The mouse is let go, and the camera stops with it. How unevenly its reports come is
    /// remembered for the next time.
    pub fn stop(&mut self) {
        self.last = None;
        self.shares.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: f32 = 1.0 / 60.0;

    /// Shows pictures of so many reports each, a unit to the right in every one.
    fn shown(steady: &mut Steady, reports: impl IntoIterator<Item = usize>) -> Vec<f32> {
        let show = |n: usize| steady.show([n as f32, 0.0], n, PICTURE)[0];
        reports.into_iter().map(show).collect()
    }

    /// The mean difference between neighbours, over the mean.
    fn unevenness(of: &[f32]) -> f32 {
        let apart: f32 = of.windows(2).map(|w| (w[0] - w[1]).abs()).sum();
        apart / (of.len() - 1) as f32 / (of.iter().sum::<f32>() / of.len() as f32)
    }

    #[test]
    fn movement_that_comes_evenly_is_shown_at_once() {
        let mut steady = Steady::default();
        let reports = [16, 17, 16, 15, 17, 16, 16, 18];
        let as_it_came: Vec<f32> = reports.map(|n| n as f32).to_vec();
        assert_eq!(shown(&mut steady, reports), as_it_came);
        // A slow mouse has one report or two for a picture, and is no cause to wait.
        let mut steady = Steady::default();
        assert_eq!(
            shown(&mut steady, [2, 2, 3, 1, 2, 0, 2])
                .iter()
                .sum::<f32>(),
            12.0
        );
    }

    #[test]
    fn clumps_are_evened_out_and_nothing_is_lost() {
        // As they came on a busy machine, from a hand that moved evenly.
        let clumps = [31, 25, 1, 26, 3, 29, 16, 1, 3, 38, 1, 1, 27, 7, 30, 2];
        let reports: Vec<usize> = clumps.iter().copied().cycle().take(160).collect();
        let mut steady = Steady::default();
        let all = shown(&mut steady, reports.iter().copied());
        let came: Vec<f32> = reports.iter().map(|n| *n as f32).collect();
        let (before, after) = (unevenness(&came[16..]), unevenness(&all[16..]));
        assert!(after < before * 0.45, "{after} of {before}");

        let rest = shown(&mut steady, [0, 0, 0, 0]);
        let sum: f32 = all.iter().chain(&rest).sum();
        assert!((sum - came.iter().sum::<f32>()).abs() < 0.1);

        // Once they come evenly again the camera is soon with the hand.
        shown(&mut steady, std::iter::repeat_n(16, 60));
        assert_eq!(shown(&mut steady, [16, 16]), [16.0, 16.0]);
    }

    #[test]
    fn it_ends_soon_after_the_hand_does() {
        let mut steady = Steady::default();
        shown(&mut steady, [1, 40, 1, 40, 1, 40, 1, 40]);
        let after = shown(&mut steady, [0, 0, 0, 0]);
        assert!(after[0] > 0.0);
        assert_eq!(after[3], 0.0);
    }
}
