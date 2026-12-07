//! Infinite Villager Trades for Starling Preview (Sunrise 26.3).
//!
//! - `trade_with_villager`: after every completed trade (including each
//!   iteration of a single throw-all / shift-click), resets the offer's use
//!   counter and demand so it never shows the red out-of-stock cross and never
//!   gets more expensive from repeated trading. Discounts from Hero of the
//!   Village and zombie curing (`special_price_diff`) are left untouched.
//! - `entity_interact`: when a player right-clicks a merchant with the main
//!   hand, restocks any already-locked offers before vanilla opens the trading
//!   screen, so villagers locked before installing the mod work right away.
//!
//! All four behaviours can be toggled live on the phone in
//! **Options > Mods > Infinite Villager Trades > Config** (Arabic & English).

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use mod_api::{
    self, EntityInteractEvent, Hand, Hooks, Host, HostSide, InteractionResult, Registrar,
    RegistrationContext, ServerHost, SettingError, SettingKey, SettingSpec, TradeWithVillagerEvent,
};

const MOD_ID: &str = "infinite_trades";
const VILLAGER: &str = "minecraft:villager";
const WANDERING_TRADER: &str = "minecraft:wandering_trader";
const CATEGORY_KEY: &str = "infinite_trades.settings.category";

/// Player-facing switches, read live from the mod's settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rules {
    infinite_uses: bool,
    no_demand_markup: bool,
    unlock_on_interact: bool,
    wandering_trader: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            infinite_uses: true,
            no_demand_markup: true,
            unlock_on_interact: true,
            wandering_trader: true,
        }
    }
}

impl Rules {
    /// Whether this mod manages the given trader entity type.
    fn covers(self, kind: &str) -> bool {
        kind == VILLAGER || (self.wandering_trader && kind == WANDERING_TRADER)
    }

    /// Whether either stock or demand editing is active.
    fn edits_offers(self) -> bool {
        self.infinite_uses || self.no_demand_markup
    }
}

/// The stock and demand fields of an offer, kept separate from `MerchantOffer`
/// so the rules can be unit-tested with `cargo test` without game handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stock {
    uses: i32,
    max_uses: i32,
    demand: i32,
}

/// Applied to the post-take offer snapshot, before the next take is checked.
fn tune_after_trade(stock: Stock, rules: Rules) -> Stock {
    let mut next = stock;
    if rules.infinite_uses {
        next.uses = 0;
        // A zero/negative limit would stay locked even with uses = 0.
        if next.max_uses < 1 {
            next.max_uses = 1;
        }
    }
    if rules.no_demand_markup {
        next.demand = 0;
    }
    next
}

/// Applied to each stored offer when a player interacts with the merchant.
fn tune_on_interact(stock: Stock, rules: Rules) -> Stock {
    tune_after_trade(stock, rules)
}

#[derive(Default)]
struct InfiniteTrades {
    infinite_uses: OnceLock<SettingKey>,
    no_demand_markup: OnceLock<SettingKey>,
    unlock_on_interact: OnceLock<SettingKey>,
    wandering_trader: OnceLock<SettingKey>,
}

fn remember(slot: &OnceLock<SettingKey>, registered: Result<SettingKey, SettingError>) {
    if let Ok(key) = registered {
        let _ = slot.set(key);
    }
}

fn read_flag<H: Host + ?Sized>(host: &H, slot: &OnceLock<SettingKey>, default: bool) -> bool {
    match slot.get() {
        Some(&key) => host.setting_bool(key).unwrap_or(default),
        None => default,
    }
}

impl InfiniteTrades {
    fn rules<H: Host + ?Sized>(&self, host: &H) -> Rules {
        let defaults = Rules::default();
        Rules {
            infinite_uses: read_flag(host, &self.infinite_uses, defaults.infinite_uses),
            no_demand_markup: read_flag(host, &self.no_demand_markup, defaults.no_demand_markup),
            unlock_on_interact: read_flag(
                host,
                &self.unlock_on_interact,
                defaults.unlock_on_interact,
            ),
            wandering_trader: read_flag(
                host,
                &self.wandering_trader,
                defaults.wandering_trader,
            ),
        }
    }
}

#[mod_api::sunrise_mod]
impl Hooks for InfiniteTrades {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let settings = [
            (
                "infinite_uses",
                &self.infinite_uses,
                Rules::default().infinite_uses,
            ),
            (
                "no_demand_markup",
                &self.no_demand_markup,
                Rules::default().no_demand_markup,
            ),
            (
                "unlock_on_interact",
                &self.unlock_on_interact,
                Rules::default().unlock_on_interact,
            ),
            (
                "wandering_trader",
                &self.wandering_trader,
                Rules::default().wandering_trader,
            ),
        ];
        for (key, slot, default) in settings {
            let label = format!("infinite_trades.settings.{key}");
            let tooltip = format!("infinite_trades.settings.{key}.tooltip");
            remember(
                slot,
                registrar.register_setting(SettingSpec::toggle(key, label, default).tooltip(tooltip)),
            );
            let _ = registrar.categorize_setting(key, CATEGORY_KEY);
        }
    }

    fn trade_with_villager(
        &self,
        host: &mut dyn ServerHost,
        event: &mut TradeWithVillagerEvent<'_>,
    ) {
        if !host.on(MOD_ID) {
            return;
        }
        let rules = self.rules(host);
        if !rules.edits_offers() || !rules.covers(event.kind) {
            return;
        }
        let stock = Stock {
            uses: event.offer.uses,
            max_uses: event.offer.max_uses,
            demand: event.offer.demand,
        };
        let tuned = tune_after_trade(stock, rules);
        if tuned != stock {
            event.offer.uses = tuned.uses;
            event.offer.max_uses = tuned.max_uses;
            event.offer.demand = tuned.demand;
        }
    }

    fn entity_interact(
        &self,
        host: HostSide<'_>,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        if event.hand != Hand::Main || !host.on(MOD_ID) {
            return None;
        }
        let rules = self.rules(host);
        if !rules.unlock_on_interact || !rules.edits_offers() || !rules.covers(event.kind) {
            return None;
        }
        let Ok(id) = u32::try_from(event.entity) else {
            return None;
        };
        let Some(merchant) = host.entity(id).and_then(|entity| host.merchant(entity)) else {
            return None;
        };
        let Some(offers) = merchant.offers(host) else {
            return None;
        };
        for (index, mut offer) in offers.into_iter().enumerate() {
            let stock = Stock {
                uses: offer.uses,
                max_uses: offer.max_uses,
                demand: offer.demand,
            };
            let tuned = tune_on_interact(stock, rules);
            if tuned != stock {
                offer.uses = tuned.uses;
                offer.max_uses = tuned.max_uses;
                offer.demand = tuned.demand;
                let _ = merchant.set_offer(host, index as u32, offer);
            }
        }
        // Leave the interaction unanswered so vanilla opens the trading screen.
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_trades_never_lock_even_with_one_use_limit() {
        let rules = Rules::default();
        let mut stock = Stock {
            uses: 0,
            max_uses: 1,
            demand: 0,
        };
        for _ in 0..1000 {
            assert!(stock.uses < stock.max_uses, "offer must be in stock");
            stock.uses += 1;
            stock = tune_after_trade(stock, rules);
        }
        assert_eq!(
            stock,
            Stock {
                uses: 0,
                max_uses: 1,
                demand: 0
            }
        );
    }

    #[test]
    fn interacting_unlocks_previously_exhausted_villagers_and_clears_demand() {
        let locked = Stock {
            uses: 12,
            max_uses: 12,
            demand: 24,
        };
        assert_eq!(
            tune_on_interact(locked, Rules::default()),
            Stock {
                uses: 0,
                max_uses: 12,
                demand: 0
            }
        );
    }

    #[test]
    fn broken_zero_limit_is_repaired() {
        let broken = Stock {
            uses: 5,
            max_uses: 0,
            demand: 3,
        };
        let fixed = tune_on_interact(broken, Rules::default());
        assert_eq!(fixed.max_uses, 1);
        assert_eq!(fixed.uses, 0);
        assert_eq!(fixed.demand, 0);
    }

    #[test]
    fn demand_only_mode_keeps_vanilla_stock_limits() {
        let rules = Rules {
            infinite_uses: false,
            ..Rules::default()
        };
        let traded = Stock {
            uses: 12,
            max_uses: 12,
            demand: 10,
        };
        assert_eq!(
            tune_after_trade(traded, rules),
            Stock {
                uses: 12,
                max_uses: 12,
                demand: 0
            }
        );
    }

    #[test]
    fn all_toggles_off_leave_vanilla_untouched() {
        let rules = Rules {
            infinite_uses: false,
            no_demand_markup: false,
            unlock_on_interact: false,
            wandering_trader: false,
        };
        let vanilla = Stock {
            uses: 4,
            max_uses: 12,
            demand: 6,
        };
        assert!(!rules.edits_offers());
        assert!(!rules.covers(WANDERING_TRADER));
        assert!(rules.covers(VILLAGER));
        assert_eq!(tune_after_trade(vanilla, rules), vanilla);
        assert_eq!(tune_on_interact(vanilla, rules), vanilla);
    }
}
