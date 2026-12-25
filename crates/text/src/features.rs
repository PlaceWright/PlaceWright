//! The OpenType features a text asks for by name: `OpenTypeFeatures`.

use harfrust::Feature;

/// The features that can be asked for: those a font offers as a choice of looks. One that
/// a script needs to be written at all is always on.
const OFFERED: [&str; 42] = [
    "aalt", "afrc", "c2pc", "c2sc", "calt", "case", "ccmp", "clig", "cpsp", "cswh", "dlig", "expt",
    "fina", "frac", "hist", "hlig", "init", "isol", "kern", "liga", "lnum", "locl", "mark", "medi",
    "mgrk", "nalt", "onum", "ordn", "ornm", "pcap", "pnum", "rlig", "salt", "sinf", "smcp", "subs",
    "sups", "swsh", "titl", "tnum", "unic", "zero",
];

/// Whether a tag is one of the numbered sets: `ss01` to `ss20`, or `cv01` to `cv99`.
fn is_numbered(tag: &str) -> bool {
    let most = match tag.get(..2) {
        Some("ss") => 20,
        Some("cv") => 99,
        _ => return false,
    };
    let number = tag.get(2..).and_then(|number| number.parse::<u8>().ok());
    number.is_some_and(|number| (1..=most).contains(&number))
}

/// Reads a list of features with commas between. The error is what
/// `OpenTypeFeaturesError` says.
pub(crate) fn parse(list: &str) -> Result<Vec<Feature>, String> {
    if list.trim().is_empty() {
        return Ok(Vec::new());
    }
    list.split(',')
        .map(|entry| {
            let entry = entry.trim();
            let feature: Feature = entry
                .parse()
                .map_err(|_| "Failed to parse features.".to_owned())?;
            if entry.contains('[') {
                return Err("Partial feature enabling not supported.".to_owned());
            }
            let tag = feature.tag.to_string();
            if !OFFERED.contains(&tag.as_str()) && !is_numbered(&tag) {
                return Err(format!("Unsupported feature: {}", tag.trim_end()));
            }
            Ok(feature)
        })
        .collect()
}

/// What is wrong with a list of features: empty if nothing is.
pub fn features_error(list: &str) -> String {
    parse(list).err().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_read_or_said_to_be_wrong() {
        let read = parse("zero, -liga,ss03=2").unwrap();
        let values: Vec<u32> = read.iter().map(|feature| feature.value).collect();
        assert_eq!(values, [1, 0, 2]);
        assert_eq!(features_error(""), "");
        assert_eq!(features_error("zero,,"), "Failed to parse features.");
        assert_eq!(features_error("nonsense"), "Failed to parse features.");
        assert_eq!(features_error("zero,abcd"), "Unsupported feature: abcd");
        assert_eq!(features_error("ss21"), "Unsupported feature: ss21");
        assert_eq!(
            features_error("zero[1:3]"),
            "Partial feature enabling not supported."
        );
    }
}
