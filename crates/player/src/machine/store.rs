//! Google Play, as the store of the device the game is on: what a player buys through on
//! Android. `dev.placewright.player.Billing` calls Google's library and passes its answers
//! here, on threads of the system's own; the game asks for them each step.
//!
//! What is heard is kept by the process and not by a client, so that nothing is lost while
//! the player is away, or between the client of one server and that of the next. What the
//! process itself loses, when it ends, Google still has, and is asked for by the next client.
//!
//! A purchase's token, and what Google says of it, go to the game's server and nowhere else:
//! nothing here writes them to the log.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use placewright_payments::google_play::{handed, PLAN};
use placewright_roles::{DeviceStore, StoreSaid, StoreSale};

use super::log;

/// What is asked of Google's library. None of it waits.
trait Library {
    /// Answered with [`Heard::price`].
    fn price(&self, product: &str, monthly: bool);

    /// Opens Google's screen. Answered with [`Heard::purchase`] or [`Heard::ended`].
    fn buy(&self, sale: &StoreSale);

    /// Answered with [`Heard::purchase`] for each purchase that is not finished, and then
    /// [`Heard::looked`].
    fn look(&self);

    /// Answered with [`Heard::consumed`].
    fn consume(&self, order: &str, token: &str);
}

/// What the library answers with: its `BillingResponseCode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Code(i32);

impl Code {
    const OK: Code = Code(0);
    const USER_CANCELED: Code = Code(1);
    const ITEM_NOT_OWNED: Code = Code(8);

    /// Nothing can be bought here: there is no Google Play, or nobody is logged in to it.
    fn is_no_store(self) -> bool {
        // FEATURE_NOT_SUPPORTED and BILLING_UNAVAILABLE.
        matches!(self.0, -2 | 3)
    }

    /// It may go another time.
    fn is_passing(self) -> bool {
        // SERVICE_DISCONNECTED, SERVICE_UNAVAILABLE, ERROR and NETWORK_ERROR.
        matches!(self.0, -1 | 2 | 6 | 12)
    }
}

/// The sale Google's screen was opened for.
struct Open {
    order: String,
    /// Whether the player closed it. Google is then asked whether they have bought it all the
    /// same, as it says this also of a payment that goes on in another app.
    closed: bool,
}

/// What Google said and the game has not heard yet.
#[derive(Default)]
struct Heard {
    says: Vec<StoreSaid>,
    open: Option<Open>,
    /// The purchases the client was told of, as they were. Google is asked often, and tells
    /// of each every time.
    told: HashSet<String>,
}

impl Heard {
    fn say(&mut self, said: StoreSaid) {
        if !self.says.contains(&said) {
            self.says.push(said);
        }
    }

    /// What a product costs, if it was found.
    fn price(&mut self, product: &str, code: Code, price: Option<String>) {
        let product = product.to_owned();
        self.say(match code {
            code if code.is_no_store() => StoreSaid::NoStore { product },
            code if code.is_passing() => StoreSaid::NotReached { product },
            _ => StoreSaid::Price { product, price },
        });
    }

    fn purchase(&mut self, order: &str, handed: String) {
        if self.open.as_ref().is_some_and(|open| open.order == order) {
            self.open = None;
        }
        if self.told.insert(handed.clone()) {
            log::note("Google Play has a purchase that is not finished");
            self.say(StoreSaid::Purchase {
                order: order.to_owned(),
                token: handed,
            });
        }
    }

    /// The sale that is open ended with no purchase told. Google is to be asked after this
    /// what there is.
    fn ended(&mut self, code: Code, why: &str) {
        // One fault may be told twice, as it is found and as the sale ends.
        let Some(open) = &mut self.open else {
            return;
        };
        if code == Code::USER_CANCELED {
            open.closed = true;
            return;
        }
        let order = std::mem::take(&mut open.order);
        self.open = None;
        let why = format!("{why} (code {})", code.0);
        self.say(StoreSaid::Failed { order, why });
    }

    /// Google has told of every purchase there is, or cannot. `is_after` says that it was
    /// asked after the last sale ended.
    fn looked(&mut self, code: Code, is_after: bool) {
        let Some(open) = self.open.take_if(|open| is_after && open.closed) else {
            return;
        };
        let order = open.order;
        self.say(match code {
            Code::OK => StoreSaid::Closed { order },
            // An order that is closed is dropped, and this one may be paid.
            code => StoreSaid::Failed {
                order,
                why: format!(
                    "the player closed it, and whether it was bought is not known (code {})",
                    code.0
                ),
            },
        });
    }

    fn consumed(&mut self, order: &str, code: Code) {
        if matches!(code, Code::OK | Code::ITEM_NOT_OWNED) {
            self.say(StoreSaid::Finished {
                order: order.to_owned(),
            });
        }
    }
}

/// What is heard, kept for as long as the process runs.
struct Ear(Mutex<Option<Heard>>);

impl Ear {
    const fn new() -> Ear {
        Ear(Mutex::new(None))
    }

    fn heard<T>(&self, change: impl FnOnce(&mut Heard) -> T) -> T {
        let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        change(heard.get_or_insert_default())
    }
}

/// The store, as one client has it.
struct Play<L, E> {
    library: L,
    ear: E,
}

impl<L: Library, E: std::ops::Deref<Target = Ear>> DeviceStore for Play<L, E> {
    fn price(&mut self, product: &str, monthly: bool) {
        self.library.price(product, monthly);
    }

    fn buy(&mut self, sale: &StoreSale) {
        log::note(&format!("Google Play is asked to sell {}", sale.product));
        self.ear.heard(|heard| {
            heard.open = Some(Open {
                order: sale.order.clone(),
                closed: false,
            });
        });
        self.library.buy(sale);
    }

    fn unfinished(&mut self) {
        // This client was told of none yet.
        self.ear.heard(|heard| heard.told.clear());
        self.library.look();
    }

    fn finish(&mut self, order: &str, token: &str) {
        let purchase = token.split(',').next().unwrap_or_default();
        self.library.consume(order, purchase);
    }

    fn poll(&mut self) -> Vec<StoreSaid> {
        self.ear.heard(|heard| std::mem::take(&mut heard.says))
    }
}

/// The store of this device, for a client that is about to join. A device with no Google Play
/// has none.
#[cfg(target_os = "android")]
pub fn open() -> Option<Box<dyn DeviceStore>> {
    phone::open()
}

#[cfg(not(target_os = "android"))]
pub fn open() -> Option<Box<dyn DeviceStore>> {
    None
}

/// `Billing` calls the functions at the end by their names, on the thread of the system's own
/// events.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod phone {
    use jni::errors::{LogErrorAndDefault, Result};
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::signature::MethodSignature;
    use jni::strings::JNIStr;
    use jni::sys::{jboolean, jint};
    use jni::{jni_sig, jni_str, Env, EnvUnowned};

    use super::*;
    use crate::machine::hand;

    static EAR: Ear = Ear::new();

    pub fn open() -> Option<Box<dyn DeviceStore>> {
        let has = with_billing(|env, billing| {
            let has = env.call_method(billing, jni_str!("isHere"), jni_sig!(() -> boolean), &[]);
            has?.z()
        });
        if has != Some(true) {
            log::note("this device has no Google Play, so nothing can be bought on it");
            return None;
        }
        Some(Box::new(Play {
            library: Google,
            ear: &EAR,
        }))
    }

    /// Runs `ask` with the activity's `Billing`. One that fails is in the log, by its kind and
    /// never by what was asked.
    fn with_billing<T>(ask: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> Option<T> {
        let asked = hand::with_activity(|env, activity| {
            let of = jni_sig!(() -> dev.placewright.player.Billing);
            let billing = env.call_method(activity, jni_str!("billing"), of, &[])?;
            ask(env, &billing.l()?)
        })?;
        asked
            .inspect_err(|error| log::say(&format!("Google Play cannot be asked: {error}")))
            .ok()
    }

    /// Calls a method of `Billing` that takes these texts.
    fn tell<const N: usize>(name: &JNIStr, of: MethodSignature, texts: [&str; N]) {
        with_billing(|env, billing| {
            let mut given = Vec::with_capacity(N);
            for text in texts {
                given.push(env.new_string(text)?);
            }
            let given: Vec<_> = given.iter().map(|text| JValue::Object(text)).collect();
            env.call_method(billing, name, of, &given)?;
            Ok(())
        });
    }

    /// Google's library, through `Billing`.
    struct Google;

    impl Library for Google {
        fn price(&self, product: &str, monthly: bool) {
            let of = jni_sig!((JString, JString) -> void);
            let plan = if monthly { PLAN } else { "" };
            tell(jni_str!("price"), of, [product, plan]);
        }

        fn buy(&self, sale: &StoreSale) {
            let of = jni_sig!((JString, JString, JString) -> void);
            let texts = [&*sale.product, &sale.account, &sale.order];
            tell(jni_str!("buy"), of, texts);
        }

        fn look(&self) {
            tell(jni_str!("look"), jni_sig!(() -> void), []);
        }

        fn consume(&self, order: &str, token: &str) {
            let of = jni_sig!((JString, JString) -> void);
            tell(jni_str!("consume"), of, [order, token]);
        }
    }

    /// Hears the library's answer: its texts, each empty where Java has none.
    fn hear<const N: usize>(
        mut env: EnvUnowned,
        texts: [JString; N],
        hear: impl FnOnce(&mut Heard, [String; N]),
    ) {
        let heard = env.with_env(|env| -> Result<()> {
            let mut read = [const { String::new() }; N];
            for (read, text) in read.iter_mut().zip(&texts) {
                if !text.is_null() {
                    *read = text.try_to_string(env)?;
                }
            }
            EAR.heard(|heard| hear(heard, read));
            Ok(())
        });
        heard.resolve::<LogErrorAndDefault>();
    }

    // SAFETY of the names: they are made from that of the one class that has them.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardPrice<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        product: JString<'a>,
        code: jint,
        price: JString<'a>,
    ) {
        hear(env, [product, price], |heard, [product, price]| {
            if price.is_empty() {
                log::note(&format!(
                    "Google Play gives no price for {product} (code {code})"
                ));
            }
            let price = (!price.is_empty()).then_some(price);
            heard.price(&product, Code(code), price);
        });
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardPurchase<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        order: JString<'a>,
        token: JString<'a>,
        json: JString<'a>,
        signature: JString<'a>,
    ) {
        let texts = [order, token, json, signature];
        hear(env, texts, |heard, [order, token, json, signature]| {
            heard.purchase(&order, handed(&token, &json, &signature));
        });
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardEnd<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        code: jint,
        why: JString<'a>,
    ) {
        hear(env, [why], |heard, [why]| {
            log::note(&format!(
                "Google Play ended a sale with no purchase (code {code})"
            ));
            heard.ended(Code(code), &why);
        });
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardAll<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        code: jint,
        is_after: jboolean,
    ) {
        hear(env, [], |heard, []| {
            if Code(code) != Code::OK {
                log::note(&format!(
                    "Google Play does not say what was bought (code {code})"
                ));
            }
            heard.looked(Code(code), is_after);
        });
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardConsumed<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        order: JString<'a>,
        code: jint,
    ) {
        hear(env, [order], |heard, [order]| {
            let did = match Code(code) {
                Code::OK => "finished",
                _ => "did not finish",
            };
            log::note(&format!("Google Play {did} a purchase (code {code})"));
            heard.consumed(&order, Code(code));
        });
    }

    /// Whether Google Play is connected to, for the log.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_Billing_heardSetup<'a>(
        env: EnvUnowned<'a>,
        _: JClass<'a>,
        code: jint,
        why: JString<'a>,
    ) {
        hear(env, [why], |_, [why]| match Code(code) {
            Code::OK => log::note("Google Play is connected"),
            _ => log::note(&format!("Google Play is not there: {why} (code {code})")),
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
