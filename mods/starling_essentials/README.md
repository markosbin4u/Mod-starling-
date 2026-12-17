# Starling Essentials

`v0.1.0` · **Starling v0.9.3** · Minecraft Java 26.3 · Native, both sides

Starling Essentials adds personal homes, shared travel points, teleport requests and server tools. The Android menu sends the same commands as chat; server code checks permissions and owns the data.

## Android install

1. Use the 64-bit ARM version of Starling **0.9.3**. Open `starling_essentials.smod` with Starling.
2. A local native mod triggers the trusted-native-code warning. Continue only if you trust the source.
3. Open **Options > Mods > Compile**, wait for the result, then restart Starling. Open **Options > Mods > Config** for Essentials or type `/essentials` (`/ess`) in chat.
4. For remote multiplayer, the server must also load this mod. Players without the client mod can use the server commands in chat, but do not get the custom screen. Do not install this package on 0.9.2 or earlier Horizon builds.

## Commands

| Area | Commands |
| --- | --- |
| Homes | `/sethome [name]`, `/home [name]`, `/delhome [name]`, `/homes` |
| Warps | `/setwarp <name>`*, `/warp <name>`, `/delwarp <name>`*, `/warps` |
| Spawn | `/setspawn`*, `/spawn` |
| Teleport | `/tpa <player>`, `/tpahere <player>`, `/tpaccept [player]`, `/tpdeny [player]`, `/tpcancel [player]`, `/tprequests`, `/back` |
| Kits | `/kit [name]`, `/kits`, `/setkit <name> <item-id> <count>`*, `/delkit <name>`* |
| Player | `/heal [player]`*, `/feed [player]`*, `/fly [player]`*, `/god [player]`* |
| World | `/day`*, `/noon`*, `/night`*, `/sun`*, `/rain`*, `/thunder`* |
| Game mode | `/gm <mode>`*, `/gmc`*, `/gms`*, `/gma`*, `/gmsp`* |
| Menu | `/essentials`, `/ess` · client only; `/essdata` refreshes the client menu cache |
| Settings | `/esssetting <index> <value>`* · indices 0 timeout seconds, 1 kit cooldown seconds, 2 home limit |

\* Integrated-world owner or operator (permission level 2+). Time, weather and game mode run with the invoking player's vanilla permission, so a no-cheats single-player world can still refuse them. A home without a name is `home`. Names use 1–24 lowercase ASCII letters, digits, underscores and hyphens. A kit currently contains one ordinary item stack, for example `/setkit starter minecraft:bread 16`. No kits or mod spawn point are installed by default. `/setspawn` sets the mod destination, not the vanilla respawn position. Teleport requests need another online player. Requests expire, are removed on logout, and are not written to disk. `/back` uses the latest completed mod teleport's origin or recorded death location in this server session. Teleports do not search for a safe landing; set destinations on safe ground. Flight and invulnerability use vanilla abilities, which vanilla may reset on a mode change or rejoin.

The phone screen has eight tabs. Add actions prefill chat for the name or selector; actions with complete arguments send through chat immediately. Swipe or use Prev/Next to move through the rows. Deletes ask for confirmation. The server sends only this player's home names, public warp and kit names, and their incoming request senders; the menu caps each list at 128 entries. The Settings tab edits the registered client settings at the title screen and the registered server settings when joined. The server remains authoritative: changing a client's setting cannot override remote server permissions.

## Save data

`<world>/sunrise-mod-data/starling_essentials/data-v1.txt` is written through a flushed temporary file and rename. Homes and kit cooldowns use the server's UUID. A missing file is treated as empty; invalid or oversized data is not overwritten. Back up the world folder before upgrading a native mod.

## Verification and packaging

The target is the released `v0.9.3` commit `e8f7d1528fd3384287110e52b62f770e0bae0df6`. `python3 tools/check_essentials_093.py` uses that tag's API source for host Cargo check, unit tests and Clippy without building the game. The repository's deterministic source packer can make the Android source `.smod` independently of the official tool. Starling's release does not publish a matching signed SDK bundle for `cargo sunrise-mod`; the repository package must not be represented as an artifact from `cargo sunrise-mod build`.

No Android phone or in-game render is available to this development environment. Verify Compile, menu touch, and a second client's teleport and permission behavior before distributing it as a tested release.
