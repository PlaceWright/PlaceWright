//! How many requests this server may make of the data store: one budget for each type
//! of request, filled a little at a time at a rate that grows with the players.

/// One allowance: what is left, and when that was last brought up to date.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bucket {
    pub(crate) left: f64,
    at: f64,
}

impl Bucket {
    pub(crate) fn new(left: f64, now: f64) -> Self {
        Bucket { left, at: now }
    }

    /// Adds what has come since the last call. It holds one minute's worth; what it
    /// was given beyond that at first stays until it is used.
    pub(crate) fn fill(&mut self, per_minute: f64, now: f64) {
        let come = (now - self.at).max(0.0) * per_minute / 60.0;
        self.at = now;
        if self.left < per_minute {
            self.left = (self.left + come).min(per_minute);
        }
    }

    /// Takes one or more, if there is enough.
    pub(crate) fn take(&mut self, count: f64) -> bool {
        // A sixtieth of a second's worth at a time adds up to a hair under one.
        let enough = self.left + 1e-6 >= count;
        if enough {
            self.left -= count;
        }
        enough
    }
}

/// How many types `DataStoreRequestType` has.
const TYPES: usize = 17;

pub(crate) const GET: usize = 0;
pub(crate) const SET_INCREMENT: usize = 1;
pub(crate) const UPDATE: usize = 2;
pub(crate) const GET_SORTED: usize = 3;
pub(crate) const SET_INCREMENT_SORTED: usize = 4;
pub(crate) const ON_UPDATE: usize = 5;
pub(crate) const LIST: usize = 6;
pub(crate) const GET_VERSION: usize = 7;
pub(crate) const REMOVE_VERSION: usize = 8;
pub(crate) const STANDARD_READ: usize = 9;
pub(crate) const STANDARD_WRITE: usize = 10;
pub(crate) const STANDARD_LIST: usize = 11;
pub(crate) const STANDARD_REMOVE: usize = 12;
pub(crate) const ORDERED_READ: usize = 13;
pub(crate) const ORDERED_WRITE: usize = 14;
pub(crate) const ORDERED_LIST: usize = 15;
pub(crate) const ORDERED_REMOVE: usize = 16;

/// Requests a minute for each type: for the server, and for each player in it.
const RATES: [(f64, f64); TYPES] = [
    (60.0, 40.0),
    (60.0, 40.0),
    (60.0, 40.0),
    (5.0, 2.0),
    (30.0, 5.0),
    (15.0, 0.0),
    (5.0, 2.0),
    (5.0, 2.0),
    (5.0, 2.0),
    (60.0, 40.0),
    (60.0, 40.0),
    (5.0, 2.0),
    (60.0, 40.0),
    (60.0, 40.0),
    (30.0, 5.0),
    (5.0, 2.0),
    (30.0, 5.0),
];

/// How many minutes' worth a new server is given at once.
const BURST: f64 = 100.0;

/// The most a script may set the two rates of each type to, or `None` for a type whose
/// rate is not its own.
const HIGHEST: [Option<(f64, f64)>; TYPES] = {
    const NEW: Option<(f64, f64)> = Some((10_000.0, 200.0));
    [
        Some((60.0, 40.0)),
        Some((60.0, 40.0)),
        None,
        Some((5.0, 2.0)),
        Some((30.0, 5.0)),
        None,
        Some((5.0, 2.0)),
        Some((5.0, 2.0)),
        Some((5.0, 2.0)),
        NEW,
        NEW,
        NEW,
        NEW,
        NEW,
        NEW,
        NEW,
        NEW,
    ]
};

/// The budgets a request of an older type counts against: the least of them is what
/// the type has left, and setting its rate sets theirs.
fn stands_for(kind: usize) -> &'static [usize] {
    match kind {
        GET => &[STANDARD_READ, ORDERED_READ],
        SET_INCREMENT => &[STANDARD_WRITE, STANDARD_REMOVE],
        UPDATE => &[STANDARD_READ, STANDARD_WRITE],
        GET_SORTED => &[ORDERED_LIST],
        SET_INCREMENT_SORTED => &[ORDERED_WRITE, ORDERED_REMOVE],
        LIST => &[STANDARD_LIST],
        _ => &[],
    }
}

/// Every budget of a server.
pub(crate) struct Budgets {
    rates: [(f64, f64); TYPES],
    buckets: [Bucket; TYPES],
    players: f64,
}

impl Budgets {
    pub(crate) fn new(now: f64) -> Self {
        let mut buckets = RATES.map(|(server, _)| Bucket::new(server * BURST, now));
        buckets[ON_UPDATE].left = RATES[ON_UPDATE].0;
        Budgets {
            rates: RATES,
            buckets,
            players: 0.0,
        }
    }

    pub(crate) fn fill(&mut self, players: usize, now: f64) {
        self.players = players as f64;
        for (bucket, (server, each)) in self.buckets.iter_mut().zip(self.rates) {
            bucket.fill(server + each * self.players, now);
        }
    }

    /// Takes a request from each of the budgets, or from none if one of them lacks it.
    pub(crate) fn take(&mut self, uses: &[(usize, f64)]) -> bool {
        let before = self.buckets;
        let enough = uses
            .iter()
            .all(|&(kind, count)| self.buckets[kind].take(count));
        if !enough {
            self.buckets = before;
        }
        enough
    }

    /// Takes a request from a budget that is only told and holds nothing back.
    pub(crate) fn count(&mut self, kind: usize) {
        self.buckets[kind].left = (self.buckets[kind].left - 1.0).max(0.0);
    }

    /// The requests of a type that may be made now.
    pub(crate) fn left(&self, kind: usize) -> i64 {
        let of = |kind: usize| (self.buckets[kind].left + 1e-6).floor() as i64;
        match stands_for(kind) {
            [] => of(kind),
            kinds => kinds.iter().map(|&kind| of(kind)).min().unwrap_or(0),
        }
    }

    /// Sets a type's rates. `name` is the type as a script writes it.
    pub(crate) fn set_rate(
        &mut self,
        kind: usize,
        name: &str,
        server: f64,
        each: f64,
    ) -> Result<(), String> {
        let Some((most, most_each)) = HIGHEST[kind] else {
            return Err(format!(
                "SetRateLimitForRequestType: Does not apply to {name}."
            ));
        };
        for (what, given, most) in [("base", server, most), ("per player", each, most_each)] {
            if !(0.0..=most).contains(&given) {
                return Err(format!(
                    "SetRateLimitForRequestType: proposed {what} limit {given} for {name} \
                     is out of range [0, {most}]."
                ));
            }
        }
        let kinds = match stands_for(kind) {
            [] => &[kind][..],
            kinds => kinds,
        };
        for &kind in kinds {
            self.rates[kind] = (server, each);
            // What was saved up at the old rate is not kept past a lower one.
            let full = server + each * self.players;
            self.buckets[kind].left = self.buckets[kind].left.min(full);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_starts_with_a_burst_and_fills_to_a_minutes_worth() {
        let mut budgets = Budgets::new(0.0);
        assert_eq!(budgets.left(GET), 6000);
        assert_eq!(budgets.left(GET_SORTED), 500);
        assert_eq!(budgets.left(ON_UPDATE), 15);
        assert!(budgets.take(&[(STANDARD_READ, 6000.0)]));
        assert!(!budgets.take(&[(STANDARD_WRITE, 1.0), (STANDARD_READ, 1.0)]));
        // Nothing is taken unless all of it can be.
        assert_eq!(budgets.left(STANDARD_WRITE), 6000);
        assert_eq!(budgets.left(UPDATE), 0);
        budgets.fill(0, 1.0);
        assert_eq!(budgets.left(GET), 1);
        budgets.fill(1, 31.0);
        assert_eq!(budgets.left(GET), 51);
        budgets.fill(1, 1000.0);
        assert_eq!(budgets.left(GET), 100);
    }

    #[test]
    fn a_rate_may_be_set_within_its_range() {
        let mut budgets = Budgets::new(0.0);
        let name = "DataStoreRequestType.GetAsync";
        assert_eq!(
            budgets.set_rate(GET, name, 100.0, 0.0),
            Err("SetRateLimitForRequestType: proposed base limit 100 for \
                 DataStoreRequestType.GetAsync is out of range [0, 60]."
                .to_owned())
        );
        assert!(budgets.set_rate(UPDATE, name, 1.0, 1.0).is_err());
        assert_eq!(budgets.set_rate(STANDARD_LIST, name, 9000.0, 0.0), Ok(()));
        budgets.set_rate(GET, name, 6.0, 0.0).unwrap();
        assert_eq!(budgets.left(STANDARD_READ), 6);
        assert_eq!(budgets.left(ORDERED_READ), 6);
    }
}
