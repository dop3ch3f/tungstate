use serde::{Deserialize, Serialize};

/// What the store says about this person, as Kotlin and Swift report it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The lifetime purchase is theirs, here or restored from another phone
    /// on the same store account.
    pub owned: bool,
    /// When the free trial item was taken, in milliseconds since 1970. iPhone
    /// only: there the trial is a free store item, so the store remembers it.
    pub trial_started_ms: Option<u64>,
    /// The lifetime price in the person's own currency ("$19.99", "₦9,900"),
    /// when the store could be reached to ask.
    pub price: Option<String>,
    /// The person closed the store's sheet without buying.
    #[serde(default)]
    pub cancelled: bool,
}

/// Which `RevenueCat` project and products this build sells.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// The public SDK key for this platform (`appl_…` or `goog_…`). Public by
    /// design: it can only read and start purchases, never grant them.
    pub api_key: String,
    /// The entitlement the lifetime product unlocks.
    pub entitlement: String,
    /// The free item that starts the trial on iPhone; unused on Android.
    pub trial_product: String,
}
