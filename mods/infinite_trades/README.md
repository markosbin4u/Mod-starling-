<div align="center">
  <img src="icon.png" width="96" height="96" alt="Infinite Villager Trades icon">

  # Infinite Villager Trades

  Unlimited villager &amp; wandering trader trading for **Starling Preview** — without removing vanilla discounts, XP, or base prices.

  `infinite_trades` · `v0.1.0` · ⚙️ **Native** (`mod_api::Hooks`) · `side = "both"` · ✅ **Tested on Android ARM64**

  **[⬇️ Download `.smod`](https://raw.githubusercontent.com/markosbin4u/Mod-starling-/arena/7fbc5fa3-mod-starling/dist/infinite_trades.smod)** · [Repo package](../../dist/infinite_trades.smod) · [Catalog entry](../../MODS.md) · [MIT](../../LICENSE)

</div>

---

## Features

- **Never out of stock:** resets `offer.uses = 0` after every completed take — including each iteration of a multi-take click (Shift-click / take-all) — and repairs `max_uses < 1`.
- **No demand price hikes:** resets `offer.demand = 0` so repeating a trade never inflates its cost, while **Hero of the Village** and **zombie-curing** discounts (`special_price_diff`), `price_multiplier`, `xp`, and `reward_exp` stay untouched.
- **Instant restock on interact:** right-clicking a merchant with your main hand restocks offers that were already locked before you installed the mod, then lets the normal trading screen open.
- **Wandering Trader support:** applies the same rules to wandering traders (toggleable).
- **Live config in English &amp; Arabic:** four toggles under **Options > Mods > Infinite Villager Trades > Config** (`en_us` + `ar_sa`), read live without recompiling.
- **Phone-friendly by design:** no `tick` or `frame` hooks, no mixins, `#![forbid(unsafe_code)]`, and every hook checks `host.on("infinite_trades")` so disabling the mod takes effect immediately.

> **Balance note:** this is a world-side trading QoL/tweak mod for your own worlds and LAN sessions. It intentionally removes villager restock waits and demand markup; it is not a client cheat or PvP utility.

## Install on Android

**Requirements:** Starling **Preview** (Sunrise `.smod` builds — developed and verified on **Preview 8**, `preview-2026.12.05`, Minecraft Java **26.3**), Android **ARM64 (64-bit)**, and an internet connection for the first compile.

1. Download **`infinite_trades.smod`** from the link above.
2. Open it from **Downloads** or your file manager and choose **Open with → Starling Preview**. Starling imports it as a native mod (`sunrise-native-mods/`).
3. Enter a world and open **Options > Mods**. Make sure **Infinite Villager Trades** is enabled.
4. Tap **Compile** at the top of the Mods screen and wait for `libinfinite_trades.so` to build (if the build server is busy, retry shortly or use **Use GitHub (slower)**).
5. **Restart the game**, then right-click any villager and trade freely.

**After updating Starling Preview:** open **Options > Mods → Compile** again, then restart — each APK build compiles against its own exact Sunrise revision.

## Settings

All four settings default to **enabled** and can be changed live in **Options > Mods > Infinite Villager Trades > Config**:

| Setting key | Default | What it controls |
| --- | :---: | --- |
| `infinite_uses` | `true` | Reset `uses` to `0` after each take and keep `max_uses >= 1` |
| `no_demand_markup` | `true` | Zero `demand` after trading while preserving `special_price_diff` discounts |
| `unlock_on_interact` | `true` | Restock locked offers when interacting with a merchant (main hand) |
| `wandering_trader` | `true` | Apply the same rules to the Wandering Trader |

## How it works

The mod uses only plain `mod_api::Hooks`, so Starling's **Compile v2** builds it as a standalone per-mod `dylib`:

- **`register`:** stores four `SettingKey`s in `OnceLock`s and groups them under one localized category with tooltips.
- **`trade_with_villager(&mut dyn ServerHost, ...)`:** runs after each take from a merchant offer and tunes the live offer snapshot before the next iteration of the same click. Pure decision logic lives in `Stock`, `Rules`, and `tune_after_trade`, covered by unit tests.
- **`entity_interact` (`HostSide::Server`, `Hand::Main`):** reads offers through `host.merchant(...)`, writes only offers whose stock/demand changed via `merchant.set_offer(...)`, and returns `None` so vanilla interaction continues normally.

Deliberately **not** setting `max_uses = i32::MAX`: vanilla `update_demand()` derives price changes from `max_uses`, which would collapse prices to `1`. Resetting `uses`/`demand` keeps vanilla base pricing intact.

## Build, check & test

From the **repository root** (Python 3.11+, standard library only):

```bash
python3 tools/smod.py check infinite_trades
python3 tools/smod.py build infinite_trades   # writes dist/infinite_trades.smod deterministically
python3 tools/smod.py icon infinite_trades    # regenerates icon.png from mod.json
```

On a PC with **Rust 1.95+** and [`cargo sunrise-mod`](https://github.com/starling-client/starling/blob/preview-2026.12.05/docs/modding/src/start/install-tool.md):

```bash
cd mods/infinite_trades
cargo test
cargo sunrise-mod check
cargo sunrise-mod build
```

Package size and SHA-256 for the current build are recorded in [`dist/mods.json`](../../dist/mods.json).
