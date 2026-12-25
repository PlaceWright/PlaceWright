//! What a player may choose to look like, and what one chose.
//!
//! The offer is in the game's pack, under `Choice` in the list of its details, so a client
//! and the server read the same one. A client shows it and sends what was picked as text;
//! the server takes of that only what is offered. A look the game says everyone has is
//! what is chosen over.

use serde_json::{json, Map, Value as Json};

use super::own::{self, Sort};

/// The part of the list that holds the offer.
pub const CHOICE: &str = "Choice";

/// Something that may be worn: its asset id and what it is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i64,
    pub name: String,
}

/// What may be chosen. A list with nothing in it is not offered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub hair: Vec<Item>,
    pub faces: Vec<Item>,
    pub shirts: Vec<Item>,
    pub pants: Vec<Item>,
    pub accessories: Vec<Item>,
    pub colors: Vec<[f32; 3]>,
    /// Whether height and width may be chosen, within [`SIZES`].
    pub size: bool,
}

/// The least and the most height and width a player may choose, and the steps between.
pub const SIZES: [f64; 2] = [0.8, 1.2];
pub const STEP: f64 = 0.05;

/// The colours of skin offered, from light to dark, and some that no skin has.
const COLORS: [[u8; 3]; 14] = [
    [255, 224, 196],
    [240, 200, 164],
    [234, 178, 136],
    [212, 154, 108],
    [180, 122, 80],
    [146, 94, 60],
    [108, 68, 46],
    [74, 48, 36],
    [150, 200, 120],
    [120, 170, 220],
    [186, 146, 214],
    [240, 170, 190],
    [226, 200, 96],
    [172, 176, 184],
];

/// The keys of what one chooses, each with the property of a `HumanoidDescription` it
/// is.
const PICKS: [(&str, &str); 5] = [
    ("Hair", "HairAccessory"),
    ("Face", "Face"),
    ("Shirt", "Shirt"),
    ("Pants", "Pants"),
    ("Accessory", "AccessoryBlob"),
];

/// The limbs that show the colour of the skin whatever is worn, and those that show it
/// under a shirt or trousers that is drawn on them.
const BARE: [&str; 3] = ["HeadColor", "LeftArmColor", "RightArmColor"];
const LEGS: [&str; 2] = ["LeftLegColor", "RightLegColor"];

/// The most bytes the text of a choice has.
const MOST_BYTES: usize = 2048;

fn numbers(of: Option<&Json>) -> impl Iterator<Item = i64> + '_ {
    let list = of.and_then(Json::as_array).into_iter().flatten();
    list.filter_map(Json::as_i64)
}

impl Offer {
    /// The offer in a pack's list of details, if the game has its players choose.
    pub fn read(list: &Map<String, Json>) -> Option<Offer> {
        let told = list.get(CHOICE)?.as_object()?;
        let is_on = |key: &str| told.get(key).and_then(Json::as_bool).unwrap_or(true);
        let assets = list.get("Assets");
        let items = |key: &str, sort: Option<Sort>| {
            let ours = own::PIECES.iter().filter(|piece| Some(piece.sort) == sort);
            let ours = ours.filter(|_| is_on("Originals")).map(|piece| Item {
                id: piece.id,
                name: piece.name.to_owned(),
            });
            let theirs = numbers(told.get(key)).map(|id| {
                let said = assets.and_then(|assets| assets.get(id.to_string()));
                let name = said.and_then(|said| said.get("Name")?.as_str());
                Item {
                    id,
                    name: name.map_or_else(|| id.to_string(), str::to_owned),
                }
            });
            // The game's own come first.
            theirs.chain(ours).collect()
        };
        let offer = Offer {
            hair: items("Hair", Some(Sort::Hair)),
            faces: items("Faces", Some(Sort::Face)),
            shirts: items("Shirts", Some(Sort::Shirt)),
            pants: items("Pants", Some(Sort::Pants)),
            accessories: items("Accessories", None),
            colors: if is_on("Colors") {
                COLORS.map(|c| c.map(|n| f32::from(n) / 255.0)).to_vec()
            } else {
                Vec::new()
            },
            size: is_on("Size"),
        };
        (offer != Offer::default()).then_some(offer)
    }

    fn items(&self, key: &str) -> &[Item] {
        match key {
            "Hair" => &self.hair,
            "Face" => &self.faces,
            "Shirt" => &self.shirts,
            "Pants" => &self.pants,
            _ => &self.accessories,
        }
    }
}

/// What a player chose. What it did not is as the game or our rig has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub hair: Option<i64>,
    pub face: Option<i64>,
    pub shirt: Option<i64>,
    pub pants: Option<i64>,
    pub accessory: Option<i64>,
    /// Which of the offer's colours.
    pub color: Option<usize>,
    pub height: Option<f64>,
    pub width: Option<f64>,
}

impl Choice {
    fn picks(&self) -> [Option<i64>; 5] {
        [self.hair, self.face, self.shirt, self.pants, self.accessory]
    }

    /// The choice as it is kept and sent.
    pub fn write(&self) -> String {
        let mut said = Map::new();
        for ((key, _), id) in PICKS.iter().zip(self.picks()) {
            if let Some(id) = id {
                said.insert((*key).to_owned(), json!(id));
            }
        }
        if let Some(color) = self.color {
            said.insert("Color".to_owned(), json!(color));
        }
        for (key, size) in [("Height", self.height), ("Width", self.width)] {
            if let Some(size) = size {
                said.insert(key.to_owned(), json!((size * 100.0).round() / 100.0));
            }
        }
        Json::Object(said).to_string()
    }

    /// The choice a text says, as far as it is offered: what is not is left out.
    pub fn read(text: &str, offer: &Offer) -> Choice {
        if text.len() > MOST_BYTES {
            return Choice::default();
        }
        let said: Map<String, Json> = serde_json::from_str(text).unwrap_or_default();
        let pick = |key: &str| {
            let id = said.get(key)?.as_i64()?;
            offer
                .items(key)
                .iter()
                .any(|item| item.id == id)
                .then_some(id)
        };
        let size = |key: &str| {
            let size = said.get(key).filter(|_| offer.size)?.as_f64()?;
            size.is_finite().then(|| size.clamp(SIZES[0], SIZES[1]))
        };
        let color = said.get("Color").and_then(Json::as_u64);
        let color = color.and_then(|color| usize::try_from(color).ok());
        Choice {
            hair: pick("Hair"),
            face: pick("Face"),
            shirt: pick("Shirt"),
            pants: pick("Pants"),
            accessory: pick("Accessory"),
            color: color.filter(|color| *color < offer.colors.len()),
            height: size("Height"),
            width: size("Width"),
        }
    }

    /// The choice as a [look](super::look), over the one everyone has.
    pub(crate) fn look(&self, offer: &Offer, everyone: Option<&Json>) -> Map<String, Json> {
        let mut look = everyone.and_then(Json::as_object).cloned();
        let look = look.get_or_insert_default();
        for ((_, property), id) in PICKS.iter().zip(self.picks()) {
            let Some(id) = id else {
                continue;
            };
            let value = match *property {
                "HairAccessory" => json!(id.to_string()),
                "AccessoryBlob" => {
                    // Beside what the game has everyone wear.
                    let had = look.get("AccessoryBlob").and_then(Json::as_str);
                    let had = had.and_then(|had| serde_json::from_str::<Vec<Json>>(had).ok());
                    let mut worn = had.unwrap_or_default();
                    worn.push(json!({ "AssetId": id }));
                    json!(Json::Array(worn).to_string())
                }
                _ => json!(id),
            };
            look.insert((*property).to_owned(), value);
        }
        if let Some(color) = self.color.and_then(|color| offer.colors.get(color)) {
            let wears = |name: &str| look.get(name).is_some_and(|id| id.as_i64() != Some(0));
            let mut limbs = BARE.to_vec();
            limbs.extend(wears("Shirt").then_some("TorsoColor"));
            limbs.extend(LEGS.iter().filter(|_| wears("Pants")));
            for limb in limbs {
                look.insert(limb.to_owned(), json!(color));
            }
        }
        let sizes = [
            ("HeightScale", self.height),
            ("WidthScale", self.width),
            ("DepthScale", self.width),
        ];
        for (property, size) in sizes {
            if let Some(size) = size {
                look.insert(property.to_owned(), json!(size));
            }
        }
        std::mem::take(look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(choice: Json) -> Option<Offer> {
        let list = json!({
            "Assets": { "7": { "Name": "Crown" } },
            "Choice": choice,
        });
        Offer::read(list.as_object().unwrap())
    }

    #[test]
    fn a_game_offers_its_own_before_ours_or_alone_or_nothing() {
        let all = offer(json!({ "Hair": [7, 8] })).unwrap();
        let names: Vec<_> = all.hair.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names[..3], ["Crown", "8", "Short, brown"]);
        assert!(all.size && all.accessories.is_empty() && !all.colors.is_empty());
        let few = json!({
            "Originals": false, "Colors": false, "Size": false, "Accessories": [7]
        });
        let few = offer(few).unwrap();
        assert!(few.hair.is_empty() && few.colors.is_empty() && !few.size);
        assert_eq!(few.accessories[0].name, "Crown");
        let none = json!({ "Originals": false, "Colors": false, "Size": false });
        assert_eq!(offer(none), None);
        assert_eq!(Offer::read(&Map::new()), None);
    }

    #[test]
    fn a_choice_reads_back_and_what_is_not_offered_is_left_out() {
        let offer = offer(json!({ "Accessories": [7] })).unwrap();
        let choice = Choice {
            hair: Some(-112),
            accessory: Some(7),
            color: Some(3),
            height: Some(1.1),
            ..Choice::default()
        };
        assert_eq!(Choice::read(&choice.write(), &offer), choice);
        let bad = r#"{"Hair":55,"Shirt":-101,"Color":99,"Height":50,"Width":"wide","X":1}"#;
        let read = Choice::read(bad, &offer);
        let tall = Choice {
            height: Some(SIZES[1]),
            ..Choice::default()
        };
        assert_eq!(read, tall);
        assert_eq!(Choice::read("no", &offer), Choice::default());
    }

    #[test]
    fn a_choice_goes_over_what_everyone_wears() {
        let offer = offer(json!({ "Accessories": [7] })).unwrap();
        let everyone = json!({
            "Shirt": 3, "Face": 4,
            "AccessoryBlob": "[{\"AssetId\":5}]",
        });
        let choice = Choice {
            face: Some(-202),
            accessory: Some(7),
            color: Some(0),
            width: Some(0.9),
            ..Choice::default()
        };
        let look = choice.look(&offer, Some(&everyone));
        assert_eq!(look["Shirt"], json!(3));
        assert_eq!(look["Face"], json!(-202));
        assert_eq!(
            look["AccessoryBlob"],
            json!("[{\"AssetId\":5},{\"AssetId\":7}]")
        );
        assert_eq!(look["DepthScale"], json!(0.9));
        // The trousers of our own rig are its legs' colour, which stays.
        assert!(look.contains_key("TorsoColor") && !look.contains_key("LeftLegColor"));
        assert!(!look.contains_key("HairAccessory"));
    }
}
