//! Whether this copy may run tungstate's tools.
//!
//! On a phone: a free day, started by the person, then the lifetime purchase.
//! Looking, planning, undo and the file basics (rename, delete, new folder)
//! are never locked; [`Paid::require`] guards only the commands that start a
//! tool's run. It is checked when a run starts and never during one, so a run
//! already going always reaches its checks and removals.
//!
//! Where the answer comes from is a [`Store`]: `RevenueCat` on a store build,
//! a stand-in in a debug build without a key, and no lock at all on desktop
//! (sold with a key, slice M2) or a phone build someone made themselves
//! without a key, which the source licence allows for their own use.

use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tungstate_journal::Journal;

pub(crate) use tauri_plugin_purchases::Status;

/// What a refused command's error starts with. The window opens the unlock
/// sheet for it rather than showing it as a failure.
pub(crate) const LOCKED: &str = "locked:";

/// How long the free trial lasts. Minutes in a debug build, so running out can
/// be tried without waiting a day.
const TRIAL_MS: u64 = if cfg!(debug_assertions) {
    5 * 60 * 1000
} else {
    24 * 60 * 60 * 1000
};

/// When the trial was started, where the store does not keep it (Android, the
/// stand-in). A reinstall wipes it with the rest of the app's data and so
/// restarts the trial, which costs at most another free day.
const TRIAL_SETTING: &str = "trial_started_ms";
/// The stand-in store's "bought", so a debug build can try the whole path.
#[cfg_attr(not(any(mobile, test)), allow(dead_code))]
const FAKE_OWNED_SETTING: &str = "fake_store_owned";

/// Where this person stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Standing {
    Owned,
    /// The trial has not been started.
    Fresh,
    Trial {
        ends_ms: u64,
    },
    Over,
}

/// Owning wins; then the trial counts from its start. A clock set back before
/// the start reads as still in the trial, which only costs us.
pub(crate) fn standing(owned: bool, trial_started_ms: Option<u64>, now_ms: u64) -> Standing {
    if owned {
        return Standing::Owned;
    }
    match trial_started_ms {
        None => Standing::Fresh,
        Some(start) => {
            let ends_ms = start.saturating_add(TRIAL_MS);
            if now_ms < ends_ms {
                Standing::Trial { ends_ms }
            } else {
                Standing::Over
            }
        }
    }
}

/// What the unlock sheet and Settings show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnlockView {
    #[serde(flatten)]
    pub standing: Standing,
    /// The lifetime price in the person's currency, when the store said.
    pub price: Option<String>,
    /// False where nothing is sold through a store (desktop, self-built).
    pub sold: bool,
    /// The person closed the store's sheet without buying.
    pub cancelled: bool,
    /// How long the free trial lasts, for the sheet to say.
    pub trial_ms: u64,
}

/// One way of knowing whether this person has paid.
pub(crate) trait Store: Send + Sync {
    /// # Errors
    /// The store could not be asked, or has never answered.
    fn status(&self, journal: &Journal) -> Result<Status, String>;
    /// Takes the free trial item, where the store keeps the trial.
    ///
    /// # Errors
    /// The store refused or could not be reached.
    fn start_trial(&self, journal: &Journal) -> Result<Status, String> {
        self.status(journal)
    }
    /// # Errors
    /// The store refused or could not be reached.
    fn buy(&self, journal: &Journal) -> Result<Status, String>;
    /// # Errors
    /// The store could not be reached.
    fn restore(&self, journal: &Journal) -> Result<Status, String>;
    /// True when the store remembers the trial (iPhone's free item). Elsewhere
    /// the journal does.
    fn keeps_trial(&self) -> bool {
        false
    }
    /// False when there is no lock at all.
    fn sold(&self) -> bool {
        true
    }
}

/// No lock: desktop, and phone builds made without a `RevenueCat` key.
pub(crate) struct Free;

impl Store for Free {
    fn status(&self, _: &Journal) -> Result<Status, String> {
        Ok(Status {
            owned: true,
            ..Status::default()
        })
    }
    fn buy(&self, journal: &Journal) -> Result<Status, String> {
        self.status(journal)
    }
    fn restore(&self, journal: &Journal) -> Result<Status, String> {
        self.status(journal)
    }
    fn sold(&self) -> bool {
        false
    }
}

/// A debug build's stand-in for the store: buying always works, and is kept
/// in the journal so a restart remembers it.
#[cfg_attr(not(any(mobile, test)), allow(dead_code))]
pub(crate) struct Fake;

impl Store for Fake {
    fn status(&self, journal: &Journal) -> Result<Status, String> {
        let owned = journal
            .setting(FAKE_OWNED_SETTING)
            .map_err(|e| e.to_string())?
            .is_some();
        Ok(Status {
            owned,
            price: Some("$19.99 (test)".to_string()),
            ..Status::default()
        })
    }
    fn buy(&self, journal: &Journal) -> Result<Status, String> {
        journal
            .remember_setting(FAKE_OWNED_SETTING, "1")
            .map_err(|e| e.to_string())?;
        self.status(journal)
    }
    fn restore(&self, journal: &Journal) -> Result<Status, String> {
        self.status(journal)
    }
}

/// The store this copy answers to, and what it said last.
#[derive(Default)]
pub(crate) struct Paid {
    store: OnceLock<Box<dyn Store>>,
    last: Mutex<Option<Status>>,
}

impl Paid {
    /// Sets the store once, at startup; a second call is ignored.
    pub(crate) fn install(&self, store: Box<dyn Store>) {
        let _ = self.store.set(store);
    }

    fn store(&self) -> &dyn Store {
        self.store.get().map_or(&Free, |store| store.as_ref())
    }

    /// Asks the store again and remembers its answer. Where the app keeps the
    /// trial itself, a store that cannot be reached costs only the price:
    /// the last answer and the journal still say where the person stands.
    ///
    /// # Errors
    /// The store keeps the trial, and could not be asked.
    pub(crate) fn refresh(&self, journal: &Journal) -> Result<UnlockView, String> {
        match self.store().status(journal) {
            Ok(status) => Ok(self.remember(journal, status, now_ms())),
            Err(error) if self.store().keeps_trial() => Err(error),
            Err(error) => {
                tracing::warn!(%error, "the store could not be asked");
                Ok(self.view_of(journal, &self.last_answer(), now_ms()))
            }
        }
    }

    fn last_answer(&self) -> Status {
        crate::lock(&self.last).clone().unwrap_or_default()
    }

    /// Ok when the tools may run; otherwise an error starting with [`LOCKED`].
    ///
    /// # Errors
    /// The trial has not been started, or is over, and nothing was bought.
    pub(crate) fn require(&self, journal: &Journal) -> Result<(), String> {
        self.require_at(journal, now_ms())
    }

    fn require_at(&self, journal: &Journal, now: u64) -> Result<(), String> {
        if !self.store().sold() {
            return Ok(());
        }
        // Only the store's last answer, never a fresh ask: the commands that
        // call this run on the main thread, and RevenueCat answers on it, so
        // waiting here could hang the app. The check at launch and the unlock
        // sheet keep that answer current; a stale "no" opens the sheet, which
        // asks again.
        let status = self.last_answer();
        match self.standing_of(journal, &status, now) {
            Standing::Owned | Standing::Trial { .. } => Ok(()),
            Standing::Fresh => Err(format!(
                "{LOCKED} start the free day or buy tungstate to use this"
            )),
            Standing::Over => Err(format!(
                "{LOCKED} the free day is over; buy tungstate to keep using this"
            )),
        }
    }

    /// Starts the free day, once. Asking again never moves its start.
    ///
    /// # Errors
    /// The store refused, or the journal could not be written.
    pub(crate) fn start_trial(&self, journal: &Journal) -> Result<UnlockView, String> {
        let now = now_ms();
        let store = self.store();
        if store.keeps_trial() {
            let status = match store.status(journal)? {
                taken if taken.trial_started_ms.is_some() || taken.owned => taken,
                _ => store.start_trial(journal)?,
            };
            return Ok(self.remember(journal, status, now));
        }
        // The store has no part in this, so it is not asked: a phone with no
        // internet can still start its day.
        if journal_trial(journal).is_none() {
            journal
                .remember_setting(TRIAL_SETTING, &now.to_string())
                .map_err(|e| e.to_string())?;
        }
        Ok(self.view_of(journal, &self.last_answer(), now))
    }

    /// # Errors
    /// The store refused or could not be reached.
    pub(crate) fn buy(&self, journal: &Journal) -> Result<UnlockView, String> {
        let status = self.store().buy(journal)?;
        Ok(self.remember(journal, status, now_ms()))
    }

    /// # Errors
    /// The store could not be reached.
    pub(crate) fn restore(&self, journal: &Journal) -> Result<UnlockView, String> {
        let status = self.store().restore(journal)?;
        Ok(self.remember(journal, status, now_ms()))
    }

    fn standing_of(&self, journal: &Journal, status: &Status, now: u64) -> Standing {
        let started = if self.store().keeps_trial() {
            status.trial_started_ms
        } else {
            journal_trial(journal)
        };
        standing(status.owned, started, now)
    }

    fn view_of(&self, journal: &Journal, status: &Status, now: u64) -> UnlockView {
        UnlockView {
            standing: self.standing_of(journal, status, now),
            price: status.price.clone(),
            sold: self.store().sold(),
            cancelled: status.cancelled,
            trial_ms: TRIAL_MS,
        }
    }

    fn remember(&self, journal: &Journal, status: Status, now: u64) -> UnlockView {
        let view = self.view_of(journal, &status, now);
        // "Closed the sheet" was about this one ask, not where they stand.
        *crate::lock(&self.last) = Some(Status {
            cancelled: false,
            ..status
        });
        view
    }
}

fn journal_trial(journal: &Journal) -> Option<u64> {
    journal
        .setting(TRIAL_SETTING)
        .ok()
        .flatten()
        .and_then(|value| value.parse().ok())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The store for this build: `RevenueCat` when a key was built in, the stand-in
/// for a debug build without one, otherwise no lock.
#[cfg(mobile)]
pub(crate) fn store_for(app: &tauri::AppHandle) -> Box<dyn Store> {
    match phone::setup() {
        Some(setup) => Box::new(phone::RevenueCat::new(app.clone(), setup)),
        None if cfg!(debug_assertions) => Box::new(Fake),
        None => Box::new(Free),
    }
}

#[cfg(desktop)]
pub(crate) fn store_for(_app: &tauri::AppHandle) -> Box<dyn Store> {
    Box::new(Free)
}

#[cfg(mobile)]
mod phone {
    use std::sync::OnceLock;

    use tauri::AppHandle;
    use tauri_plugin_purchases::{PurchasesExt, Setup, Status};
    use tungstate_journal::Journal;

    use super::Store;

    /// `RevenueCat`'s keys and names, built in from the environment. The keys
    /// are `RevenueCat`'s public SDK keys, safe to ship inside an app.
    pub(super) fn setup() -> Option<Setup> {
        #[cfg(target_os = "ios")]
        let key = option_env!("TUNGSTATE_RC_APPLE_KEY");
        #[cfg(target_os = "android")]
        let key = option_env!("TUNGSTATE_RC_GOOGLE_KEY");
        let key = key.filter(|key| !key.is_empty())?;
        Some(Setup {
            api_key: key.to_string(),
            entitlement: option_env!("TUNGSTATE_RC_ENTITLEMENT")
                .unwrap_or("pro")
                .to_string(),
            trial_product: option_env!("TUNGSTATE_IOS_TRIAL_PRODUCT")
                .unwrap_or("tungstate.trial")
                .to_string(),
        })
    }

    pub(super) struct RevenueCat {
        app: AppHandle,
        setup: Setup,
        /// Configured on first use, from a worker thread: the call waits on
        /// the phone's side, which must not happen on the main thread.
        configured: OnceLock<Result<(), String>>,
    }

    impl RevenueCat {
        pub(super) fn new(app: AppHandle, setup: Setup) -> Self {
            Self {
                app,
                setup,
                configured: OnceLock::new(),
            }
        }

        fn ready(&self) -> Result<&tauri_plugin_purchases::Purchases<tauri::Wry>, String> {
            let purchases = self.app.purchases();
            self.configured
                .get_or_init(|| purchases.configure(&self.setup).map_err(|e| e.to_string()))
                .clone()?;
            Ok(purchases)
        }
    }

    impl Store for RevenueCat {
        fn status(&self, _: &Journal) -> Result<Status, String> {
            self.ready()?.status().map_err(|e| e.to_string())
        }
        fn start_trial(&self, _: &Journal) -> Result<Status, String> {
            self.ready()?.start_trial().map_err(|e| e.to_string())
        }
        fn buy(&self, _: &Journal) -> Result<Status, String> {
            self.ready()?.buy().map_err(|e| e.to_string())
        }
        fn restore(&self, _: &Journal) -> Result<Status, String> {
            self.ready()?.restore().map_err(|e| e.to_string())
        }
        fn keeps_trial(&self) -> bool {
            cfg!(target_os = "ios")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    const HOUR: u64 = 60 * 60 * 1000;

    #[test]
    fn owning_wins_over_any_trial() {
        assert_eq!(standing(true, None, 0), Standing::Owned);
        assert_eq!(standing(true, Some(0), u64::MAX), Standing::Owned);
    }

    #[test]
    fn the_trial_runs_from_its_start_and_then_ends() {
        let start = 1_000 * HOUR;
        assert_eq!(standing(false, None, start), Standing::Fresh);
        assert_eq!(
            standing(false, Some(start), start + 1),
            Standing::Trial {
                ends_ms: start + TRIAL_MS
            }
        );
        assert_eq!(
            standing(false, Some(start), start + TRIAL_MS),
            Standing::Over
        );
        // A clock wound back reads as still trying, never as locked.
        assert!(matches!(
            standing(false, Some(start), start - HOUR),
            Standing::Trial { .. }
        ));
    }

    /// A store whose "owned" can be flipped, standing in for a purchase made
    /// on another phone.
    #[derive(Default)]
    struct Shop {
        owned: AtomicBool,
    }

    impl Store for Shop {
        fn status(&self, _: &Journal) -> Result<Status, String> {
            Ok(Status {
                owned: self.owned.load(Ordering::SeqCst),
                ..Status::default()
            })
        }
        fn buy(&self, journal: &Journal) -> Result<Status, String> {
            self.owned.store(true, Ordering::SeqCst);
            self.status(journal)
        }
        fn restore(&self, journal: &Journal) -> Result<Status, String> {
            self.status(journal)
        }
    }

    fn paid(store: impl Store + 'static) -> (Paid, Journal) {
        let paid = Paid::default();
        paid.install(Box::new(store));
        (paid, Journal::open_in_memory().expect("journal"))
    }

    #[test]
    fn tools_are_refused_until_the_trial_starts_then_allowed() {
        let (paid, journal) = paid(Shop::default());
        let refused = paid.require(&journal).unwrap_err();
        assert!(refused.starts_with(LOCKED), "{refused}");

        let view = paid.start_trial(&journal).unwrap();
        assert!(matches!(view.standing, Standing::Trial { .. }));
        assert_eq!(paid.require(&journal), Ok(()));
    }

    #[test]
    fn starting_the_trial_again_never_moves_its_start() {
        let (paid, journal) = paid(Shop::default());
        journal.remember_setting(TRIAL_SETTING, "5").unwrap();
        paid.start_trial(&journal).unwrap();
        assert_eq!(journal_trial(&journal), Some(5));
        assert!(paid.require(&journal).unwrap_err().contains("over"));
    }

    #[test]
    fn a_purchase_unlocks_after_the_trial_is_over() {
        let (paid, journal) = paid(Shop::default());
        journal.remember_setting(TRIAL_SETTING, "0").unwrap();
        assert!(paid.require(&journal).is_err());
        assert_eq!(paid.buy(&journal).unwrap().standing, Standing::Owned);
        assert_eq!(paid.require(&journal), Ok(()));
    }

    #[test]
    fn a_purchase_made_elsewhere_counts_once_the_store_is_asked_again() {
        struct Shared(std::sync::Arc<Shop>);
        impl Store for Shared {
            fn status(&self, j: &Journal) -> Result<Status, String> {
                self.0.status(j)
            }
            fn buy(&self, j: &Journal) -> Result<Status, String> {
                self.0.buy(j)
            }
            fn restore(&self, j: &Journal) -> Result<Status, String> {
                self.0.restore(j)
            }
        }
        let shop = std::sync::Arc::new(Shop::default());
        let (paid, journal) = paid(Shared(std::sync::Arc::clone(&shop)));
        assert!(paid.require(&journal).is_err());
        // Bought on another phone with the same store account: the gate only
        // reads the last answer, so it waits for the next ask.
        shop.owned.store(true, Ordering::SeqCst);
        assert!(paid.require(&journal).is_err());
        assert_eq!(paid.refresh(&journal).unwrap().standing, Standing::Owned);
        assert_eq!(paid.require(&journal), Ok(()));
    }

    /// A store with no internet.
    struct Offline;

    impl Store for Offline {
        fn status(&self, _: &Journal) -> Result<Status, String> {
            Err("no internet".into())
        }
        fn buy(&self, journal: &Journal) -> Result<Status, String> {
            self.status(journal)
        }
        fn restore(&self, journal: &Journal) -> Result<Status, String> {
            self.status(journal)
        }
    }

    #[test]
    fn the_free_day_starts_and_is_read_without_the_store() {
        let (paid, journal) = paid(Offline);
        assert_eq!(paid.refresh(&journal).unwrap().standing, Standing::Fresh);
        let view = paid.start_trial(&journal).unwrap();
        assert!(matches!(view.standing, Standing::Trial { .. }));
        assert!(matches!(
            paid.refresh(&journal).unwrap().standing,
            Standing::Trial { .. }
        ));
        assert_eq!(paid.require(&journal), Ok(()));
        assert!(paid.buy(&journal).is_err());
    }

    #[test]
    fn a_purchase_still_counts_when_the_store_goes_quiet() {
        let (paid, journal) = paid(Offline);
        *crate::lock(&paid.last) = Some(Status {
            owned: true,
            ..Status::default()
        });
        assert_eq!(paid.refresh(&journal).unwrap().standing, Standing::Owned);
    }

    #[test]
    fn nothing_is_locked_where_nothing_is_sold() {
        let (paid, journal) = paid(Free);
        assert_eq!(paid.require(&journal), Ok(()));
        assert!(!paid.refresh(&journal).unwrap().sold);
        // And before any store is installed at all.
        assert_eq!(Paid::default().require(&journal), Ok(()));
    }

    #[test]
    fn the_stand_in_remembers_a_purchase() {
        let (paid, journal) = paid(Fake);
        assert!(paid.require(&journal).is_err());
        paid.buy(&journal).unwrap();
        let again = Paid::default();
        again.install(Box::new(Fake));
        again.refresh(&journal).unwrap();
        assert_eq!(again.require(&journal), Ok(()));
    }

    #[test]
    fn the_window_reads_a_flat_shape() {
        let view = UnlockView {
            standing: Standing::Trial { ends_ms: 7 },
            price: Some("$19.99".into()),
            sold: true,
            cancelled: false,
            trial_ms: 24 * HOUR,
        };
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["state"], "trial");
        assert_eq!(json["endsMs"], 7);
        assert_eq!(json["trialMs"], 24 * HOUR);
    }
}
