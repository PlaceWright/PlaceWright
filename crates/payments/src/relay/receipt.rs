//! The receipt a relay signs for what was paid, which is all a single-player game believes.

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use placewright_roles::{Money, Order, OrderId};
use serde_json::{json, Value};

use super::item_name;

/// What is signed begins so, as `relay.mjs` has it.
const SIGNED: &str = "placewright-receipt-1.";

/// What was signed, if the relay signed it and as what `before` stands for.
pub(super) fn said(key: &VerifyingKey, before: &str, receipt: &str) -> Option<Value> {
    let (body, signature) = receipt.split_once('.')?;
    let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
    let signature = Signature::from_slice(&signature).ok()?;
    let signed = format!("{before}{body}");
    key.verify_strict(signed.as_bytes(), &signature).ok()?;
    serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(body).ok()?).ok()
}

/// The key of a relay's receipts as the game has it: the public half, as text.
pub(super) fn read_key(text: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = BASE64_URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// A new key to sign receipts with: its public half, and the whole of it as a JSON Web
/// Key, which only the relay's host may have.
pub fn make_key() -> Result<(String, String), String> {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).map_err(|error| format!("cannot make a key: {error}"))?;
    let key = SigningKey::from_bytes(&seed);
    let public = BASE64_URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
    let private = BASE64_URL_SAFE_NO_PAD.encode(seed);
    let whole = json!({ "kty": "OKP", "crv": "Ed25519", "x": public, "d": private });
    Ok((public, whole.to_string()))
}

/// What was paid for an order, if the receipt is the relay's own and is for this order, what
/// it is of and the payment that was begun for it. One for anything else is as good as none.
pub(super) fn paid(
    key: &VerifyingKey,
    receipt: &str,
    id: &OrderId,
    order: &Order,
) -> Option<Money> {
    let said = said(key, SIGNED, receipt)?;
    let is = |name: &str, what: &str| said[name].as_str() == Some(what);
    let ours = is("game", &id.game.0.to_string())
        && is("player", &id.user.to_string())
        && is("order", &id.to_string())
        && is("item", &item_name(order.goods, order.item))
        && is("payment", order.begun.as_deref()?);
    let money = || Money::parse(said["amount"].as_str()?, said["currency"].as_str()?);
    ours.then(money)?
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, Goods};

    use super::*;

    /// The receipt `relay/tests/relay.test.mjs` has the relay sign.
    const KNOWN: &str = include_str!("../../relay/tests/receipt.json");

    fn order() -> (OrderId, Order) {
        let id = OrderId {
            game: GameId(9),
            user: 1,
            unique: "ab".repeat(16),
        };
        let order = Order {
            goods: Goods::Product,
            item: 71,
            robux: 300,
            through: String::new(),
            amount: Money::new(300, "USD"),
            place: 1,
            made_ms: 5,
            begun: Some("ORDER1".to_owned()),
            token: None,
            paid: None,
        };
        (id, order)
    }

    #[test]
    fn the_relays_receipt_is_believed_for_what_it_is_of_alone() {
        let known: Value = serde_json::from_str(KNOWN).unwrap();
        let key = read_key(known["jwk"]["x"].as_str().unwrap()).unwrap();
        let receipt = known["receipt"].as_str().unwrap();
        let (id, order) = order();
        let money = Money::new(300, "USD");
        assert_eq!(paid(&key, receipt, &id, &order), money);

        // For another order, player, item or payment it is none.
        let refused = |change: &dyn Fn(&mut OrderId, &mut Order)| {
            let (mut id, mut order) = (id.clone(), order.clone());
            change(&mut id, &mut order);
            assert_eq!(paid(&key, receipt, &id, &order), None);
        };
        refused(&|id, _| id.unique = "cd".repeat(16));
        refused(&|id, _| id.user = 2);
        refused(&|id, _| id.game = GameId(8));
        refused(&|_, order| order.item = 72);
        refused(&|_, order| order.goods = Goods::Pass);
        refused(&|_, order| order.begun = Some("ORDER2".to_owned()));
        refused(&|_, order| order.begun = None);

        // Changed, or signed by anyone else, it is none.
        let (body, signature) = receipt.split_once('.').unwrap();
        let dearer = String::from_utf8(BASE64_URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        let dearer = BASE64_URL_SAFE_NO_PAD.encode(dearer.replace("3.00", "9.00"));
        for wrong in [
            format!("{dearer}.{signature}"),
            body.to_owned(),
            format!("{body}."),
            String::new(),
        ] {
            assert_eq!(paid(&key, &wrong, &id, &order), None, "{wrong}");
        }
        let (other, _) = make_key().unwrap();
        let other = read_key(&other).unwrap();
        assert_eq!(paid(&other, receipt, &id, &order), None);
    }

    #[test]
    fn a_key_made_here_is_one_the_relay_can_sign_with() {
        let (public, whole) = make_key().unwrap();
        let whole: Value = serde_json::from_str(&whole).unwrap();
        assert_eq!(whole["x"], public.as_str());
        let seed = BASE64_URL_SAFE_NO_PAD.decode(whole["d"].as_str().unwrap());
        let key = SigningKey::from_bytes(&seed.unwrap().try_into().unwrap());
        assert_eq!(read_key(&public).unwrap(), key.verifying_key());
        assert_ne!(make_key().unwrap().0, public);
    }
}
