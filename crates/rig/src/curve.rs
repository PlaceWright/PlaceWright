//! Curves: values keyed at times, as `FloatCurve`, `RotationCurve` and `MarkerCurve`
//! hold them, how one is read between its keys, and the bytes a model file keeps one in.
//!
//! The segment from a key to the next follows the first key's interpolation. `Cubic` is
//! a Hermite spline from the first key's right tangent to the second's left tangent, in
//! value per second; a tangent that is not set counts as zero. Between two rotations the
//! spline gives the share of the turn that is done, from 0 to 1.
//!
//! The bytes are the `ValuesAndTimes` property of the three classes, little-endian: a
//! version, a count and that many values, then another version, a count and that many
//! times. A time is in ticks, 2400 to the second.

use placewright_core::value::slerp;

/// How a curve goes from one key to the next: the item of `KeyInterpolationMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolation {
    /// The first key's value holds until the next.
    Constant,
    /// At a steady rate.
    Linear,
    /// Along a spline shaped by the keys' tangents.
    #[default]
    Cubic,
}

impl Interpolation {
    /// The number of the `KeyInterpolationMode` item.
    pub fn number(self) -> u32 {
        match self {
            Interpolation::Constant => 0,
            Interpolation::Linear => 1,
            Interpolation::Cubic => 2,
        }
    }

    /// The mode of that `KeyInterpolationMode` item.
    pub fn from_number(number: u32) -> Option<Interpolation> {
        [
            Interpolation::Constant,
            Interpolation::Linear,
            Interpolation::Cubic,
        ]
        .into_iter()
        .find(|mode| mode.number() == number)
    }
}

/// One key of a curve: a value at a time, and the shape of the curve round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveKey<V> {
    /// Seconds from the start.
    pub time: f64,
    /// The value there.
    pub value: V,
    /// The way from this key to the next.
    pub interpolation: Interpolation,
    /// The slope the segment before arrives with, if set.
    pub left: Option<f64>,
    /// The slope the segment after leaves with, if set.
    pub right: Option<f64>,
}

impl<V> CurveKey<V> {
    /// A key with no tangent set.
    pub fn new(time: f64, value: V, interpolation: Interpolation) -> CurveKey<V> {
        CurveKey {
            time,
            value,
            interpolation,
            left: None,
            right: None,
        }
    }

    /// The number at `t` of the way, 0 to 1, from this key to the next, going from one
    /// number to another as this key's interpolation and the two tangents say.
    pub fn between(&self, next: &CurveKey<V>, from: f64, to: f64, t: f64) -> f64 {
        match self.interpolation {
            Interpolation::Constant => from,
            Interpolation::Linear => from + (to - from) * t,
            Interpolation::Cubic => {
                let span = next.time - self.time;
                let leaves = self.right.unwrap_or(0.0) * span;
                hermite(from, leaves, to, next.left.unwrap_or(0.0) * span, t)
            }
        }
    }
}

/// A key of a `FloatCurve`.
pub type FloatKey = CurveKey<f64>;

/// A key of a `RotationCurve`: a turn as a unit quaternion `[x, y, z, w]`.
pub type RotationKey = CurveKey<[f64; 4]>;

/// One marker of a `MarkerCurve`.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerKey {
    /// Seconds from the start.
    pub time: f64,
    /// The text it carries.
    pub value: String,
}

/// Something kept at a time.
pub trait Timed {
    /// Seconds from the start.
    fn time(&self) -> f64;
}

impl<V> Timed for CurveKey<V> {
    fn time(&self) -> f64 {
        self.time
    }
}

impl Timed for MarkerKey {
    fn time(&self) -> f64 {
        self.time
    }
}

/// Puts keys in time order. Of several at one time the first given is kept.
pub fn sorted<K: Timed>(mut keys: Vec<K>) -> Vec<K> {
    keys.sort_by(|a, b| a.time().total_cmp(&b.time()));
    keys.dedup_by(|later, first| later.time() == first.time());
    keys
}

/// Puts a key among keys in time order, in place of any at its time. Returns whether
/// it was added rather than put in another's place, and its index from 0.
pub fn insert<K: Timed>(keys: &mut Vec<K>, key: K) -> (bool, usize) {
    let at = keys.partition_point(|k| k.time() < key.time());
    match keys.get_mut(at) {
        Some(there) if there.time() == key.time() => {
            *there = key;
            (false, at)
        }
        _ => {
            keys.insert(at, key);
            (true, at)
        }
    }
}

/// Puts a key among keys in time order. Returns `false`, and changes nothing, if there
/// is one at its time already.
pub(crate) fn add<K: Timed>(keys: &mut Vec<K>, key: K) -> bool {
    let at = keys.partition_point(|k| k.time() < key.time());
    let free = keys.get(at).is_none_or(|there| there.time() != key.time());
    if free {
        keys.insert(at, key);
    }
    free
}

/// The two keys a time is between, counted from 1 as scripts count: the last at or
/// before it, or the first of all; and the first at or after it, or the last of all.
/// Both are 0 where there are no keys.
pub fn indices_at<K: Timed>(keys: &[K], time: f64) -> (usize, usize) {
    let before = keys.partition_point(|key| key.time() <= time);
    let after = keys.partition_point(|key| key.time() < time) + 1;
    (before.max(keys.len().min(1)), after.min(keys.len()))
}

/// Where a Hermite spline is at `t` of the way, 0 to 1, between two values with the
/// slopes it leaves and arrives with, for the whole way.
fn hermite(from: f64, leaves: f64, to: f64, arrives: f64, t: f64) -> f64 {
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * from
        + (t3 - 2.0 * t2 + t) * leaves
        + (3.0 * t2 - 2.0 * t3) * to
        + (t3 - t2) * arrives
}

/// The place of a time among the keys: at one key, or part of the way between two.
pub enum Place<'k, V> {
    /// At or past the first or the last key.
    At(&'k CurveKey<V>),
    /// Between two keys, and how much of the way is gone, 0 to 1.
    Between(&'k CurveKey<V>, &'k CurveKey<V>, f64),
}

/// Where a time is among keys, or `None` if there are none.
pub fn find<V>(keys: &[CurveKey<V>], time: f64) -> Option<Place<'_, V>> {
    let next = keys.partition_point(|key| key.time <= time);
    let before = next.checked_sub(1).and_then(|index| keys.get(index));
    Some(match (before, keys.get(next)) {
        (Some(a), Some(b)) => Place::Between(a, b, (time - a.time) / (b.time - a.time)),
        (Some(key), None) | (None, Some(key)) => Place::At(key),
        (None, None) => return None,
    })
}

/// The value of a curve at a time, or `None` for one with no keys. Before its first
/// key and after its last it holds that key's value.
pub fn float_at(keys: &[FloatKey], time: f64) -> Option<f64> {
    Some(match find(keys, time)? {
        Place::At(key) => key.value,
        Place::Between(a, b, t) => a.between(b, a.value, b.value, t),
    })
}

/// The turn of a curve at a time, or `None` for one with no keys, held as
/// [`float_at`] holds a value.
pub fn rotation_at(keys: &[RotationKey], time: f64) -> Option<[f64; 4]> {
    Some(match find(keys, time)? {
        Place::At(key) => key.value,
        Place::Between(a, b, t) => slerp(a.value, b.value, a.between(b, 0.0, 1.0, t)),
    })
}

/// The order three turns about the axes are made in: the item of `RotationOrder`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RotationOrder(u32);

impl RotationOrder {
    /// The order of that `RotationOrder` item. An unknown number is `XYZ`.
    pub fn from_number(number: u32) -> RotationOrder {
        RotationOrder(if number < 6 { number } else { 0 })
    }

    /// The axes, 0 for X, in the order their turns are written: `XYZ` is
    /// `CFrame.Angles(x, 0, 0) * CFrame.Angles(0, y, 0) * CFrame.Angles(0, 0, z)`.
    pub fn axes(self) -> [usize; 3] {
        match self.0 {
            1 => [0, 2, 1],
            2 => [1, 2, 0],
            3 => [1, 0, 2],
            4 => [2, 0, 1],
            5 => [2, 1, 0],
            _ => [0, 1, 2],
        }
    }
}

/// How many ticks of a stored time make a second.
const TICKS: f64 = 2400.0;

/// The version the bytes of a `FloatCurve` and a `MarkerCurve` begin with.
const FLOAT_VERSION: u32 = 2;
/// The version the bytes of a `RotationCurve` begin with.
const ROTATION_VERSION: u32 = 1;
/// The version the times begin with.
const TIMES_VERSION: u32 = 1;

/// The bit of a float key's flags that says its left tangent is set.
const LEFT_SET: u8 = 1;
/// The bit that says its right tangent is.
const RIGHT_SET: u8 = 2;

/// Reads the bytes of a curve from the front.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn whole(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn number(&mut self) -> Option<f64> {
        let number = f32::from_le_bytes(self.take()?);
        number.is_finite().then(|| f64::from(number))
    }

    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    /// Text up to the zero that ends it.
    fn text(&mut self) -> Option<String> {
        let end = self.0.iter().position(|byte| *byte == 0)?;
        let (text, rest) = self.0.split_at(end);
        self.0 = &rest[1..];
        Some(String::from_utf8_lossy(text).into_owned())
    }

    /// The version and count that begin a list. A count of more than there are bytes
    /// is no list.
    fn count(&mut self, version: u32) -> Option<usize> {
        if self.whole()? != version {
            return None;
        }
        let count = self.whole()? as usize;
        (count <= self.0.len()).then_some(count)
    }

    /// A list of values and then the list of their times, put together.
    fn list<V>(
        mut self,
        version: u32,
        mut value: impl FnMut(&mut Self) -> Option<V>,
    ) -> Option<Vec<(f64, V)>> {
        let count = self.count(version)?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(value(&mut self)?);
        }
        if self.count(TIMES_VERSION)? != count {
            return None;
        }
        let mut out = Vec::with_capacity(count);
        for value in values {
            out.push((f64::from(self.whole()?) / TICKS, value));
        }
        Some(out)
    }
}

/// The interpolation in the low two bits of a key's first byte.
fn mode(byte: u8) -> Interpolation {
    Interpolation::from_number(u32::from(byte & 3)).unwrap_or_default()
}

/// Reads the keys of a `FloatCurve`. `None` for bytes that are not one.
pub fn read_floats(bytes: &[u8]) -> Option<Vec<FloatKey>> {
    let read = Bytes(bytes).list(FLOAT_VERSION, |from| {
        let interpolation = mode(from.byte()?);
        let flags = from.byte()?;
        let (value, left, right) = (from.number()?, from.number()?, from.number()?);
        Some(FloatKey {
            time: 0.0,
            value,
            interpolation,
            left: (flags & LEFT_SET != 0).then_some(left),
            right: (flags & RIGHT_SET != 0).then_some(right),
        })
    })?;
    let keys = read.into_iter().map(|(time, key)| FloatKey { time, ..key });
    Some(sorted(keys.collect()))
}

/// Reads the keys of a `RotationCurve`. `None` for bytes that are not one.
pub fn read_rotations(bytes: &[u8]) -> Option<Vec<RotationKey>> {
    let read = Bytes(bytes).list(ROTATION_VERSION, |from| {
        let interpolation = mode(from.byte()?);
        let value = [
            from.number()?,
            from.number()?,
            from.number()?,
            from.number()?,
        ];
        // A tangent of zero and one that is not set turn the same way.
        let set = |slope: f64| (slope != 0.0).then_some(slope);
        let (left, right) = (set(from.number()?), set(from.number()?));
        Some(RotationKey {
            time: 0.0,
            value,
            interpolation,
            left,
            right,
        })
    })?;
    let keys = read
        .into_iter()
        .map(|(time, key)| RotationKey { time, ..key });
    Some(sorted(keys.collect()))
}

/// Reads the markers of a `MarkerCurve`. `None` for bytes that are not one.
pub fn read_markers(bytes: &[u8]) -> Option<Vec<MarkerKey>> {
    let read = Bytes(bytes).list(FLOAT_VERSION, Bytes::text)?;
    let keys = read
        .into_iter()
        .map(|(time, value)| MarkerKey { time, value });
    let mut keys: Vec<MarkerKey> = keys.collect();
    keys.sort_by(|a, b| a.time().total_cmp(&b.time()));
    Some(keys)
}

/// Writes a list of values and their times. A count is held in 32 bits, which no list
/// in memory outgrows.
fn write_list<K: Timed>(version: u32, keys: &[K], value: impl Fn(&K, &mut Vec<u8>)) -> Vec<u8> {
    let count = u32::try_from(keys.len()).unwrap_or(u32::MAX).to_le_bytes();
    let mut out = version.to_le_bytes().to_vec();
    out.extend(count);
    for key in keys {
        value(key, &mut out);
    }
    out.extend(TIMES_VERSION.to_le_bytes());
    out.extend(count);
    for key in keys {
        // A time before the start, or past what the count holds, stops at the end.
        out.extend(((key.time() * TICKS).round() as u32).to_le_bytes());
    }
    out
}

fn write_number(number: f64, out: &mut Vec<u8>) {
    out.extend((number as f32).to_le_bytes());
}

/// The bytes a `FloatCurve` holds its keys in.
pub fn write_floats(keys: &[FloatKey]) -> Vec<u8> {
    write_list(FLOAT_VERSION, keys, |key, out| {
        out.push(key.interpolation.number() as u8);
        let left = if key.left.is_some() { LEFT_SET } else { 0 };
        let right = if key.right.is_some() { RIGHT_SET } else { 0 };
        out.push(left | right);
        write_number(key.value, out);
        write_number(key.left.unwrap_or(0.0), out);
        write_number(key.right.unwrap_or(0.0), out);
    })
}

/// The bytes a `RotationCurve` holds its keys in.
pub fn write_rotations(keys: &[RotationKey]) -> Vec<u8> {
    write_list(ROTATION_VERSION, keys, |key, out| {
        out.push(key.interpolation.number() as u8);
        for number in key.value {
            write_number(number, out);
        }
        write_number(key.left.unwrap_or(0.0), out);
        write_number(key.right.unwrap_or(0.0), out);
    })
}

/// The bytes a `MarkerCurve` holds its markers in.
pub fn write_markers(keys: &[MarkerKey]) -> Vec<u8> {
    write_list(FLOAT_VERSION, keys, |key, out| {
        out.extend(key.value.bytes().filter(|byte| *byte != 0));
        out.push(0);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn key(time: f64, value: f64, mode: Interpolation) -> FloatKey {
        FloatKey::new(time, value, mode)
    }

    #[test]
    fn each_segment_follows_the_mode_of_the_key_that_starts_it() {
        let keys = [
            key(1.0, 2.0, Interpolation::Constant),
            key(2.0, 4.0, Interpolation::Linear),
            key(4.0, 8.0, Interpolation::Cubic),
            key(5.0, 0.0, Interpolation::Cubic),
        ];
        for (time, value) in [
            (0.0, 2.0),
            (1.9, 2.0),
            (2.0, 4.0),
            (3.0, 6.0),
            // With no tangents the spline is slow at both ends.
            (4.25, 8.0 * (1.0 - 0.15625)),
            (4.5, 4.0),
            (9.0, 0.0),
        ] {
            let got = float_at(&keys, time).unwrap();
            assert!(near(got, value), "at {time}: {got}");
        }
        assert_eq!(float_at(&[], 1.0), None);
    }

    #[test]
    fn tangents_are_slopes_in_value_per_second() {
        let mut keys = [
            key(0.0, 0.0, Interpolation::Cubic),
            key(2.0, 6.0, Interpolation::Cubic),
        ];
        keys[0].right = Some(3.0);
        keys[1].left = Some(3.0);
        for time in [0.3, 1.0, 1.7] {
            assert!(near(float_at(&keys, time).unwrap(), 3.0 * time));
        }
        // The same slopes make a turn go at a steady rate: half of it in half the time.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let mut turn = [
            RotationKey::new(0.0, [0.0, 0.0, 0.0, 1.0], Interpolation::Cubic),
            RotationKey::new(2.0, [0.0, half, 0.0, half], Interpolation::Cubic),
        ];
        turn[0].right = Some(0.5);
        turn[1].left = Some(0.5);
        let at = rotation_at(&turn, 0.5).unwrap();
        assert!(near(at[1], (std::f64::consts::PI / 16.0).sin()));
    }

    #[test]
    fn keys_are_kept_in_order_and_one_to_a_time() {
        let linear = Interpolation::Linear;
        let mut keys = sorted(vec![
            key(2.0, 1.0, linear),
            key(1.0, 2.0, linear),
            key(2.0, 3.0, linear),
        ]);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[1].value, 1.0);
        assert_eq!(insert(&mut keys, key(1.5, 9.0, linear)), (true, 1));
        assert_eq!(insert(&mut keys, key(2.0, 9.0, linear)), (false, 2));
        assert_eq!(indices_at(&keys, 0.0), (1, 1));
        assert_eq!(indices_at(&keys, 1.5), (2, 2));
        assert_eq!(indices_at(&keys, 1.7), (2, 3));
        assert_eq!(indices_at(&keys, 9.0), (3, 3));
        assert_eq!(indices_at::<FloatKey>(&[], 9.0), (0, 0));
    }

    #[test]
    fn a_curve_reads_back_from_its_bytes() {
        let mut floats = vec![
            key(0.0, 1.5, Interpolation::Linear),
            key(0.5, -2.0, Interpolation::Cubic),
        ];
        floats[1].left = Some(0.25);
        assert_eq!(read_floats(&write_floats(&floats)), Some(floats));

        let mut turns = vec![RotationKey::new(
            1.0 / 48.0,
            [0.0, 1.0, 0.0, 0.0],
            Interpolation::Constant,
        )];
        turns[0].right = Some(2.0);
        assert_eq!(read_rotations(&write_rotations(&turns)), Some(turns));

        let markers = vec![
            MarkerKey {
                time: 0.25,
                value: "left".to_owned(),
            },
            MarkerKey {
                time: 0.25,
                value: String::new(),
            },
        ];
        assert_eq!(read_markers(&write_markers(&markers)), Some(markers));
    }

    #[test]
    fn a_curve_with_no_keys_is_the_classes_default() {
        let classes = placewright_classdata::class_db();
        let default = |class: &str| match classes.default(class, "ValuesAndTimes") {
            Some(placewright_core::Value::Bytes(bytes)) => bytes.to_vec(),
            other => panic!("{class}: {other:?}"),
        };
        assert_eq!(default("FloatCurve"), write_floats(&[]));
        assert_eq!(default("RotationCurve"), write_rotations(&[]));
        assert_eq!(default("MarkerCurve"), write_markers(&[]));
    }

    #[test]
    fn damaged_bytes_are_no_curve() {
        let good = write_floats(&[key(0.0, 1.0, Interpolation::Linear)]);
        for end in 0..good.len() {
            assert_eq!(read_floats(&good[..end]), None, "{end}");
        }
        let mut huge = good;
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read_floats(&huge), None);
        assert_eq!(read_markers(&[2, 0, 0, 0, 1, 0, 0, 0, b'a']), None);
    }
}
