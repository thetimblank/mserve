# mserve

a desktop app that helps manage and set up minecraft servers easily with full customization.

mserve is a Tauri + React desktop app for end-to-end Minecraft server management: it lets users create or import servers, run a guided setup flow (directory, jar, RAM, backups, auto-restart), control server runtime with start/stop/restart plus terminal access, manage server contents (plugins, worlds, datapacks, backups, provider-aware settings), run a Java compatibility guide that detects installed runtimes and checks them against server requirements, and use a hosting setup wizard for firewall/port-forwarding and connection basics; it also includes data repair/sync for mserve.json and in-app update handling.

mserve is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.

[Privacy Policy](PRIVACY.md) · [Terms of Service](TERMS.md) (also in the app, under Settings)

## License

The code is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE.md): use, change and share it for any noncommercial purpose, and keep the license and its copyright notice with it. Selling mserve or a changed version of it is not allowed. You can use the official releases for any server you run, see the [Terms of Service](TERMS.md).

Work by others in this repository keeps its own license, for example the fonts in `src/lib/fonts` and the background effect in `src/components/dark-veil-effect.tsx`. The app lists these and every bundled library under Settings > Third-party licenses. That list is `src/lib/third-party-licenses.json`: run `node scripts/third-party-licenses.mjs` after changing a dependency.

## Recommended IDE Setup

- [VS Code](https://code.visualstudio.com/) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)

## Development

```bash
npm install
npm run tauri dev   # Vite + Tauri window with HMR
```

See [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/testing.md](docs/testing.md).

## Releasing OTA updates

mserve updates itself through the Tauri updater plugin, which reads `latest.json`
from the latest GitHub release.

1. Bump `version` to the same semver in `package.json`, `src-tauri/Cargo.toml` and
   `src-tauri/tauri.conf.json`.
2. Add the version's section to [CHANGELOG.md](CHANGELOG.md). It becomes the release
   notes on GitHub and in the app.
3. Push a matching tag (e.g. `v3.8.0`).

The [release workflow](.github/workflows/release-tauri.yml) checks the tag matches the
three files, builds and signs the Windows and Linux installers, uploads them to the
[Releases page](https://github.com/thetimblank/mserve/releases), and publishes
`latest.json`. Don't upload assets by hand: a release without `latest.json` is
invisible to the updater.

## Error and bug reports

Reports go to [Sentry](https://sentry.io). The release workflow takes the DSN from the
`VITE_SENTRY_DSN` repository secret; without it the build still succeeds (the run shows
a warning) and has reporting off. For local builds, put it in `.env.local` (see
[.env.example](.env.example)).

- **Automatic reports:** unexpected errors in the interface (not Rust-side ones), with
  stack trace, app version and recent pages and commands. Users turn them off in
  Settings > Data & storage. Each distinct error is sent once per run, 20 at most.
- **Reports sent by hand:** the Feedback page sends the text, an optional email, the app
  version and the platform, whatever that setting says. A build without a DSN offers
  "Copy report" and Discord instead.
- **Privacy:** home folder names are replaced with `~`, and console output and element
  labels are never attached. See `src/lib/sentry.ts` before adding anything to an event,
  and keep [PRIVACY.md](PRIVACY.md) in step with it.
- **Stack traces** are readable for released builds: the release workflow uploads the
  source maps to Sentry and leaves them out of the app. It needs a Sentry organization
  auth token in the `SENTRY_AUTH_TOKEN` repository secret; without it, or if the upload
  fails, the release still builds and the run shows a warning. Local builds upload nothing.
- **In the Sentry project:** the DSN only allows sending, but anyone can extract it, so
  keep a rate limit and spike protection on, and set up an alert for new feedback. Keep
  the rule that removes the IP address and location from stored events: the privacy
  policy says they aren't kept. Leave
  the localhost inbound filter off: on Linux the app's pages come from `tauri://localhost`.

## RCON: everything mserve uses it for

mserve provisions RCON on every start of a non-proxy server and uses it for the
features below. Users can turn it off per server in **Settings > Telemetry & RCON** ("Let mserve
use RCON", mserve.json `rcon_enabled`, on by default). Turning it off writes
`enable-rcon=false` once. After that mserve never provisions RCON or connects to it,
and the RCON keys in server.properties are the user's to edit.

This is the full inventory to cover if RCON is ever replaced. Paths are under
`src-tauri/src/app/`.

| What | RCON commands | Code | When mserve started the server | Without RCON |
| --- | --- | --- | --- | --- |
| Provisioning on start | none (writes `enable-rcon=true`, a free `rcon.port`, a random 24-char `rcon.password`, `broadcast-rcon-to-ops=false`) | `support/server_properties/rcon_keys.rs` `ensure_rcon_enabled`, called from the start path in `commands/runtime/start.rs` | Every start | Skipped. The editor and the security audit can then change these keys |
| TPS in live stats and the Statistics tab | `tps` (Paper, Spigot, Folia), else `tick query` (vanilla 1.21+). Detected once, then cached | `support/telemetry/tps.rs` `collect_tps_via_rcon`, polled by `support/supervisor.rs` | RCON only | No TPS. Other stats still show |
| Players panel (who is online) | `list uuids`, `minecraft:list uuids`, `list` | `support/players.rs` `query_online_players`, via `get_online_players` in `commands/runtime/console.rs` | RCON only | Panel shows an error that says RCON is off. Op and whitelist status come from the JSON files |
| Stopping a server mserve didn't start (`running-external`, for example after mserve restarted) | `stop` (the provider's first shutdown command) | `commands/runtime/stop.rs` `stop_server_blocking` | stdin, not RCON | Only Force Kill works |
| Console commands to a server mserve didn't start | whatever the user types | `commands/runtime/console.rs` `send_server_command_blocking` | stdin, not RCON | Refused with an error |
| Reloading whitelist.json after saving it, for a server mserve didn't start | `whitelist reload` | `commands/runtime/console.rs` `reload_whitelist_blocking` | stdin, not RCON | File is saved with a warning. The server may write its old list back |
| Applying an ops or ban list edit live while the server runs | `op`, `deop`, `ban`, `pardon`, `ban-ip`, `pardon-ip` | `commands/config_files/player_lists.rs` `save_running_player_list`, via `send_list_command_blocking` in `commands/runtime/console.rs` | RCON (its reply says whether the server took it) | Sent through stdin when mserve started the server, and also staged, since stdin has no reply. Otherwise staged and merged into the file on the next start |
| Ban IP and Unban of an IP ban in the players panel | `ban-ip <name>`, `pardon-ip <ip>` (then reads `banned-ips.json` to note who the new address was for in `.mserve-ip-bans.json`) | `commands/runtime/ip_bans.rs` `ban_player_ip` / `pardon_player_ip`, via `send_list_command_blocking` in `commands/runtime/console.rs` | RCON (its reply says whether the server took it) | Not offered, since the players panel needs RCON. The banned-ips.json editor still works |
| Toybox actions (the Toybox tab, the Overview's Toybox - World panel and each player's menu), Fun events and custom buttons included | whatever the action builds (`time set day`, `gamerule keepInventory true`, `kick <name>`, `summon firework_rocket …`…), from `src/lib/toybox/actions.ts`, or a custom button's own commands; Ban IP goes through `ban_player_ip` above | `commands/runtime/console.rs` `send_server_command_blocking` | stdin, not RCON | Refused with an error for a server mserve didn't start |
| Toybox game rule values (keep items, mob griefing, sleep %…, in the Toybox and the pinned toggles on the Overview) | `gamerule <rule>` per rule, the 1.21.11+ snake_case name or the older camelCase one (`keep_inventory` / `keepInventory`) | `support/gamerules.rs` `query_gamerules`, via `get_gamerules` in `commands/runtime/console.rs` | RCON only | Their cards, toggles and fields are dimmed and disabled, and the Toybox says why |
| Toybox announcements, schedules and countdowns (the backend scheduler) | messages as `tellraw` / `title`, countdown displays (`bossbar …` every second, `title @a actionbar`), a schedule's custom command, random fun event or custom button; a restart or backup takes the normal restart and backup paths | `support/toybox_scheduler.rs`, through `send_server_command_blocking` in `commands/runtime/console.rs`; the per-second display lines through `send_display_line` | RCON for the per-second display lines (so the console isn't flooded with their replies), stdin for everything else | Display lines go through stdin too, and their replies show in the console. On a server mserve didn't start nothing can be sent, so each scheduled line fails with a note in the console |
| A custom button run for each online player (from the Toybox, the Overview or a schedule) | `list uuids` (as the players panel), then the button's commands once per player with `{player}` filled in | in the app, the player list from `get_online_players`; from a schedule, `support/toybox_scheduler.rs` `send_for_each_player` through `query_online_player_names` in `support/players.rs` | RCON for the list, stdin for the commands | The button is disabled in the app; a schedule that runs it sends nothing and notes why in the console |
| Reconnecting to a running server | none (reads `rcon.port` and `rcon.password` from server.properties) | `commands/runtime/snapshot.rs` `register_external` via `read_rcon_config` | n/a | Not read, so every RCON feature above stops working for that server |

These don't use RCON: player count, MOTD and version (Server List Ping, which also
drives sleep mode's idle check), CPU and RAM (`sysinfo`), the console of a server
mserve started (stdin), and backups.

Security: the server binds RCON like its game port (`server-ip`, or all interfaces),
so it is reachable on the LAN and protected only by the password. During a run
behind the seamless-wake relay (below) the server, RCON included, listens on
`127.0.0.1` only, and mserve connects there.

## Seamless wake (opt-in)

Settings > Sleep mode > **Seamless wake** (mserve.json `seamless_wake`, off by
default). Without it, a player who joins a sleeping server gets "the server is
waking up, rejoin in about N seconds". With it, the join waits on the loading
screen while the server starts and then lands in the world.

How it works (`src-tauri/src/app/support/wake_relay.rs`):

- mserve holds the server's public port for the whole run, not only while it
  sleeps. The server listens on `127.0.0.1` on an internal port with Paper's
  `proxies.proxy-protocol: true` (`settings.proxy-protocol` in paper.yml before
  1.19), and mserve relays every connection to it.
- Each relayed connection starts with a PROXY protocol v2 header carrying the
  player's address, so `ban-ip`, IP bans and the logs see the real IP.
- A join while asleep wakes the server. Its handshake and login are held and
  replayed once the server answers a status ping. Pings meanwhile show
  "Waking up... about N s".
- At start mserve writes `server-port` (the internal port), `server-ip=127.0.0.1`
  and proxy-protocol. It records your values in `.mserve-wake-relay.json` first
  and puts them back when the run ends or goes to sleep, at the next start or
  app launch after a crash, and when the setting is turned off. mserve.json and
  the editors keep showing the public port.

Limits:

- Only Paper, Purpur and Folia (1.18.2 or newer), and not for a server in a
  network. A server behind Velocity or BungeeCord forwarding, with
  proxy-protocol already on, or with launch flags that set its port, address
  or config files, starts without the relay and says why in the console.
- If the server takes longer than about 25 seconds to start, the held player
  gets the usual "rejoin in about N seconds" message.
- All game traffic goes through mserve while the server runs. If mserve closes,
  the server stops with it.
- Only the game port is relayed: during a relayed run RCON and query (UDP)
  answer on `127.0.0.1` only.
- Changing the setting takes effect on the next start.

## Roadmap

### Version

Using semver `vmajor.minor.fix` e.g. `v4.0.12`

### Checklist

(May not be up-to-date, in-order from most to least important)

### v4

- rework MC settings for non-advanced users (Like the server.properties, velocity.toml, etc. make these more user friendly for non-advanced users)
- improve some UI like the plugins, datapacks, and backups pages, and more
- clean up all of the animations
- Verify error reporting, and improve bug/error handling across mserve.
- double check support for providers with comprehensive tests and thorough config support, may add full spigot support, see everything that is different for each provider.

Supported Providers

- ~~Modpack servers~~ ✅
- ~~Modded servers (Forge, Fabric, Neoforge)~~ ✅
- ~~Bungee~~ ✅
- Spigot (import/detection only — no redistributable jar; requires BuildTools)
- ~~Purpur~~ ✅

---

### v5

- add tab completion to terminal using plugins/mods and matrix for vanilla
- advanced statistics systems (plugins/jvm, etc to track stats instead of v3/v4 system)
- change plugin settings?
- accounts?
- webapp?
- rehaul UI
- remote start (SSH?)
- let others connect to your mserve

---

### Potential future features

Ideas from the UX rehaul planning that were deliberately left out for now.

**Automatic port-forward check.** The hosting guide currently asks the user to test
with a friend. An automated check needs a vantage point outside the user's network,
because testing your own public IP from inside it is unreliable (many routers don't
loop back). mserve can answer the test itself with its existing Server List Ping
responder (the sleep-mode wake listener), so no real server has to run. Options:

- mcsrvstat.us API: free, but sends the user's public IP to a third party and caches
  results for a few minutes.
- A small Cloudflare Worker we host that opens a TCP connection to `ip:port`: we
  control it, and it could also back other relay features.
- UPnP (crate such as `igd-next`): let mserve open the port automatically on routers
  that allow it. It can only see mappings it created itself, and some users disable
  UPnP on purpose, so this would be opt-in.

**IPv6 address for advanced users.** Show the public IPv6 as a secondary address.
IPv4 stays primary: about half of internet connections still lack IPv6, and Windows
rotates temporary IPv6 addresses.

**Player actions for Standard/Advanced.** The beginner player-actions panel could
become an optional panel for the other tiers.
