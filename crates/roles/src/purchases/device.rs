//! A store of the device's own, which a client buys through where the payment provider has
//! no page to pay on.

/// What the device's store is asked to sell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreSale {
    /// The store's own name for the product.
    pub product: String,
    /// The game's name for the player, which tells nothing of who they are.
    pub account: String,
    /// The game's name for the order. The store must keep both with the purchase, where the
    /// server finds them when it asks the store about it.
    pub order: String,
    /// Whether it is paid each month until it is cancelled, and not once.
    pub monthly: bool,
}

/// What a device's store has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreSaid {
    /// What a product costs, as the player is to read it; `None` for one the store does not
    /// sell.
    Price {
        product: String,
        price: Option<String>,
    },
    /// The price of a product cannot be had, as nothing can be bought on this device.
    NoStore { product: String },
    /// The price of a product cannot be had now, as with no network. It may be later.
    NotReached { product: String },
    /// The player has bought something, or has agreed to and pays later. It is said of a
    /// purchase of now and of one of before that the game's server has not finished.
    Purchase {
        /// [`StoreSale::order`], as it was kept with the purchase; empty for one that was not
        /// made in the game.
        order: String,
        /// What the server asks the store after the purchase by, in the form the provider
        /// says. What is before a comma names the purchase, and what is after it may be
        /// another when the purchase is handed in again.
        token: String,
    },
    /// The player closed the store's screen, and has bought nothing.
    Closed { order: String },
    /// The store could not sell it: why, for the log. If it did after all, it says so as a
    /// `Purchase` later.
    Failed { order: String, why: String },
    /// A purchase the device was asked to [`finish`](DeviceStore::finish) is finished.
    Finished { order: String },
}

/// The store of the device a client runs on. Nothing it says is believed by the server,
/// which asks the store itself. No call waits: the answers come from [`poll`](Self::poll).
pub trait DeviceStore {
    /// Asks what a product costs, once or each month as `monthly` says. Answered with [`StoreSaid::Price`], [`StoreSaid::NoStore`]
    /// or [`StoreSaid::NotReached`].
    fn price(&mut self, product: &str, monthly: bool);

    /// Opens the store's own screen. Answered with [`StoreSaid::Purchase`],
    /// [`StoreSaid::Closed`] or [`StoreSaid::Failed`].
    fn buy(&mut self, sale: &StoreSale);

    /// Asks for every purchase that is not finished, whenever it was made. A subscription is
    /// finished once the game's server has acknowledged it with the store. Answered with a
    /// [`StoreSaid::Purchase`] for each. It is asked once by each client, as it joins.
    fn unfinished(&mut self);

    /// Finishes a purchase with the store, in a game played alone, where no server may: from
    /// then on the store knows of it no more, and the product can be bought again. `token` is
    /// what was handed in for it. Answered with [`StoreSaid::Finished`], also for one that was
    /// finished before; one that could not be finished now is not answered, and asked for again.
    fn finish(&mut self, order: &str, token: &str);

    /// What the store has said since.
    fn poll(&mut self) -> Vec<StoreSaid>;
}
