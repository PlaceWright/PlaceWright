//! Who gives way when a machine holds as many connections as it may: so that whoever takes
//! every place keeps nobody else out.
//!
//! A connection waits until somebody has joined over it, which an honest client does at
//! once. When no place is free, a newcomer is given the place of one that waits: of those
//! from wherever the most wait, the newcomer among them, the one that has waited longest.
//! Whoever holds many places so gives up their own, and one who shares their address with a
//! hundred others is refused nothing. One that has [settled](Places::settle) never gives way.
//!
//! What is kept is of the connections there are, so it is bounded as they are, and forgets
//! each as it leaves.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::net::IpAddr;

/// The places, each held by a connection from a `K`, with a `T` to reach it by.
#[derive(Debug)]
pub struct Places<K, T> {
    most: usize,
    last: u64,
    /// By number, so the oldest first.
    held: BTreeMap<u64, Place<K, T>>,
}

#[derive(Debug)]
struct Place<K, T> {
    from: K,
    reach: T,
    waits: bool,
}

/// A place that was given.
#[derive(Debug, PartialEq, Eq)]
pub struct Given<T> {
    pub number: u64,
    /// How to reach the one that gave way for it, which holds no place any more.
    pub gave_way: Option<T>,
}

impl<K: Clone + Eq + Hash, T> Places<K, T> {
    pub fn new(most: usize) -> Places<K, T> {
        Places {
            most,
            last: 0,
            held: BTreeMap::new(),
        }
    }

    /// How many are held.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Whether the next to come needs another to give way.
    pub fn is_full(&self) -> bool {
        self.held.len() >= self.most
    }

    /// Gives a place to one that comes from `from` and waits. `None` if every place is held
    /// by one that has settled.
    pub fn take(&mut self, from: K, reach: T) -> Option<Given<T>> {
        let gave_way = match self.is_full() {
            true => Some(self.give_way(&from)?),
            false => None,
        };
        self.last += 1;
        let waits = true;
        self.held.insert(self.last, Place { from, reach, waits });
        Some(Given {
            number: self.last,
            gave_way,
        })
    }

    fn give_way(&mut self, newcomer: &K) -> Option<T> {
        let mut waiting: HashMap<&K, usize> = HashMap::from([(newcomer, 1)]);
        for place in self.held.values().filter(|place| place.waits) {
            *waiting.entry(&place.from).or_default() += 1;
        }
        // Of two alike the older, which is met first.
        let mut picked: Option<(u64, usize)> = None;
        for (number, place) in self.held.iter().filter(|(_, place)| place.waits) {
            let many = waiting[&place.from];
            if picked.is_none_or(|(_, most)| many > most) {
                picked = Some((*number, many));
            }
        }
        let (number, _) = picked?;
        self.held.remove(&number).map(|place| place.reach)
    }

    /// Says where one comes from, now that it is known.
    pub fn comes_from(&mut self, number: u64, from: K) {
        if let Some(place) = self.held.get_mut(&number) {
            place.from = from;
        }
    }

    /// Somebody has joined over it: it keeps its place until it leaves.
    pub fn settle(&mut self, number: u64) {
        if let Some(place) = self.held.get_mut(&number) {
            place.waits = false;
        }
    }

    /// It is gone. Nothing for one that gave way.
    pub fn leave(&mut self, number: u64) {
        self.held.remove(&number);
    }
}

/// An address as connections are counted by: an IPv4 address, or the /64 of an IPv6 one,
/// which a provider gives one customer whole.
pub fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) >> 64 << 64).into()),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes a place reached by `name`, and gives its number and who gave way.
    fn take(
        places: &mut Places<&'static str, u32>,
        from: &'static str,
        name: u32,
    ) -> (u64, Option<u32>) {
        let given = places.take(from, name).unwrap();
        (given.number, given.gave_way)
    }

    #[test]
    fn who_holds_the_most_gives_way_and_its_oldest_first() {
        let mut places = Places::new(6);
        take(&mut places, "honest", 1);
        for name in 10..15 {
            assert_eq!(take(&mut places, "greedy", name).1, None);
        }
        assert!(places.is_full());
        assert_eq!(take(&mut places, "late", 2).1, Some(10));
        // One that comes again and again takes its own places.
        for name in 15..1000 {
            let gave = take(&mut places, "greedy", name).1.unwrap();
            assert!(gave >= 10, "{gave} gave way");
        }
        assert_eq!(places.held(), 6);
    }

    #[test]
    fn of_as_many_the_newcomers_own_give_way() {
        let mut places = Places::new(4);
        for (from, name) in [("a", 1), ("a", 2), ("b", 3), ("b", 4)] {
            take(&mut places, from, name);
        }
        assert_eq!(take(&mut places, "b", 5).1, Some(3));
        // And where nobody has more than one, the oldest of all.
        let mut places = Places::new(2);
        take(&mut places, "a", 1);
        take(&mut places, "b", 2);
        assert_eq!(take(&mut places, "c", 3).1, Some(1));
    }

    #[test]
    fn those_who_have_settled_stay_whoever_they_share_an_address_with() {
        let mut places = Places::new(3);
        for name in 0..3 {
            let (number, _) = take(&mut places, "school", name);
            places.settle(number);
        }
        assert_eq!(places.take("elsewhere", 9), None);
        places.leave(1);
        let (number, gave) = take(&mut places, "school", 4);
        assert_eq!(gave, None);
        assert_eq!(take(&mut places, "elsewhere", 5).1, Some(4));
        // What is said of one that gave way is of nobody.
        places.settle(number);
        places.comes_from(number, "elsewhere");
        places.leave(number);
        assert_eq!(places.held(), 3);
    }

    #[test]
    fn an_ipv6_address_is_counted_by_its_64() {
        let of = |text: &str| network(text.parse().unwrap());
        assert_eq!(of("2001:db8::1"), of("2001:db8::ffff:2"));
        assert_ne!(of("2001:db8::1"), of("2001:db8:0:1::1"));
        assert_ne!(of("192.0.2.1"), of("192.0.2.2"));
        assert_eq!(of("::ffff:192.0.2.1"), of("192.0.2.1"));
    }
}
