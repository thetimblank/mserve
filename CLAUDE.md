# CLAUDE.md

Guidance for Claude (and humans) working in this repo. Read this first; the
nested `src-tauri/CLAUDE.md` and `src/CLAUDE.md` go deeper when you're in those
trees.

## What this is

**mserve** is a desktop app for end-to-end Minecraft server management: create or
import servers, run a guided setup (directory → jar → RAM → backups → auto-restart),
control runtime (start/stop/restart + live terminal), manage contents (plugins,
worlds, datapacks, backups), check Java compatibility, and orchestrate multi-server
networks.

- **Shell:** [Tauri 2.10](https://tauri.app/) (Rust backend + webview frontend)
- **Frontend:** React 18 + TypeScript (strict) + Vite 6 + Tailwind 4 + shadcn/ui (Radix), React Router 7, Context for state
- **Backend:** Rust (edition 2024), SQLite via `rusqlite` (telemetry time-series), `reqwest`, `sysinfo`, hand-rolled RCON + Server-List-Ping
- **Platform:** **Windows + Linux.** Platform-specific behavior is isolated behind
  `cfg` branches: firewall (`netsh` on Windows, firewalld/ufw via pkexec on Linux),
  process lifetime (job object vs. process groups + exit hooks), Java install scan,
  and Java auto-download (zip vs. tar.gz). New backend code that touches processes,
  paths, or external tools must keep both platforms working (macOS is best-effort).

## Commands

Run from the repo root unless noted. There is no `npm run lint` script; use the
commands below.

| Task | Command |
| --- | --- |
| Install deps | `npm install` |
| Dev (Vite + Tauri window, HMR) | `npm run tauri dev` — starts Vite on `1420` (via `beforeDevCommand`) and the window. `npm run dev` alone is just Vite, so `invoke` has no backend |
| Frontend typecheck + build | `npm run build` (`tsc && vite build`) |
| Release build (signed installers) | `npm run release:build` |
| Backend compile check | `cargo check` *(run inside `src-tauri/`)* |
| Backend lint / format | `cargo clippy --all-targets -- -D warnings` / `cargo fmt` *(inside `src-tauri/`; CI gates both)* |
| Frontend tests (Vitest) | `npm run test:run` (watch: `npm run test`) |
| Backend tests (unit + fake-server integration) | `cargo test` *(inside `src-tauri/`)* |
| Real-server E2E matrix (slow, gated) | `cargo test --test e2e -- --ignored` *(inside `src-tauri/`)* |

There **is** now a layered test suite (Vitest for the frontend, `cargo test` for the
backend, plus a gated real-server E2E matrix). See [docs/testing.md](docs/testing.md)
for the full picture. A local `pre-push` git hook and the `CI` GitHub Action run the
fast layers on every change. For verifying a runtime change end-to-end by hand, see
the **run-debug** skill.

## Repo map

| Path | What's there |
| --- | --- |
| [src/](src/) | React/TS frontend — see [src/CLAUDE.md](src/CLAUDE.md) |
| [src-tauri/](src-tauri/) | Rust/Tauri backend — see [src-tauri/CLAUDE.md](src-tauri/CLAUDE.md) |
| [src-tauri/src/app/commands/](src-tauri/src/app/commands/) | Tauri IPC handlers (the API the frontend calls) |
| [src-tauri/src/app/support/](src-tauri/src/app/support/) | Backend subsystems (supervisor, telemetry, rcon, backups…) |
| [src/data/](src/data/) | React Context stores (servers, networks, user, java) |
| [src/lib/](src/lib/) | Frontend services, schemas, mappers |
| [docs/ai prompts/](docs/ai%20prompts/) | Reusable task-template prompts (`add` / `fix` / `rework`) |
| [README.md](README.md) | Human landing page + roadmap + release publishing steps |
| `.claude/skills/` | Workflow skills (release, add-tauri-command, add-provider, run-debug, issue, pr) |

## Critical conventions & gotchas

- **Releasing = bump version in THREE files to the same semver:**
  [package.json](package.json) `version`, [src-tauri/Cargo.toml](src-tauri/Cargo.toml)
  `version`, [src-tauri/tauri.conf.json](src-tauri/tauri.conf.json) `version`.
  Forgetting one breaks the OTA updater (`latest.json` derives from
  `tauri.conf.json`). Use the **release** skill. CI (`.github/workflows/release-tauri.yml`)
  fires on a pushed `v*` tag. A pre-release is `X.Y.Z-N` (number only, or the MSI
  build fails).
- **[CHANGELOG.md](CHANGELOG.md) is the one source of release notes:** a `## X.Y.Z`
  section with bullets under New, Improved and Fixed. A change a server owner notices
  adds its line to the next version's section. The workflow publishes that section as
  the GitHub release body (so as `latest.json` notes) and fails without it, and the
  app bundles the file for Settings > Updates and the "What's new" dialog
  (`lib/release-notes.ts`, `components/whats-new-dialog.tsx`).
- **A change to what the app sends or stores must update [PRIVACY.md](PRIVACY.md)** (and its
  date), which Settings bundles with [TERMS.md](TERMS.md) (`lib/legal-documents.ts`).
  `lib/legal-documents.test.ts` fails on a host the policy doesn't cover, but CI and the
  pre-push hook skip it when only `src-tauri/` or `.md` files changed: run it yourself then.
- **A dependency change must regenerate `src/lib/third-party-licenses.json`** with
  `node scripts/third-party-licenses.mjs`. Work copied in without a package (a font, a
  component) goes in that script's `EXTRAS`. The repo itself is under
  [PolyForm Noncommercial](LICENSE.md), so nothing under the GPL can be bundled.
- **IPC contract:** every `#[tauri::command]` returns `Result<T, String>` (errors
  become plain strings on the JS side). Structs crossing the boundary use
  `#[serde(rename_all = "camelCase")]`, so Rust `snake_case` fields arrive as
  `camelCase` in TS. **Exception:** the structs shaped like `mserve.json` stay
  `snake_case` on both sides: `InitServerPayload`, `RepairMserveJsonPayload`,
  `UpdateServerSettingsPayload`, `SyncMserveJsonResult`/`SyncedMserveConfig` and
  `MserveProvider` (also when nested in a camelCase struct such as
  `UpdateServerSettingsResult`). Command *names* invoked from JS stay `snake_case`
  (e.g. `invoke('start_server', …)`); top-level command args are camelCase.
- **Lifecycle states** (serialized `kebab-case`): `offline`, `starting`, `online`,
  `stopping`, `crashed`, `running-external`, `sleeping` (process parked, port held
  by the wake listener). This — not console scraping — is the authoritative server
  status, set by the supervisor via TCP port probing and by the runtime commands.
- **Backend → frontend events** (14 of them):
  - `server-runtime-state` — lifecycle change (`support/supervisor.rs` + `supervisor/run_end.rs`, `commands/runtime/`, `support/sleep_listener.rs`)
  - `server-telemetry` — a metrics sample (`support/supervisor.rs`)
  - `server-output` — a stdout/stderr console line, or a `system` line explaining a backend action (`support/runtime_io.rs`)
  - `java-download-progress` — JDK download % (`commands/java_download.rs`)
  - `server-jar-download-progress` — server jar download % (`commands/network.rs`)
  - `modpack-install-progress` — `.mrpack` install stage/progress (`commands/modpack.rs`)
  - `playit-claim-state` — playit.gg account claim flow (`support/playit.rs`)
  - `playit-tunnel-state` — per-server tunnel status/address, plus playit's progress text while starting (`support/playit.rs`)
  - `server-upnp-state` — per-server UPnP router forward status/address (`support/upnp.rs`, driven by `commands/upnp.rs`)
  - `app-close-requested` — window close/tray quit, carrying the servers a quit would stop (`app/window.rs`)
  - `app-quit-progress` — what a quit (or an update's stop) is still waiting for (`commands/runtime/quit.rs`)
  - `app-quit-cancelled` — an update didn't install, so mserve carries on (`app/window.rs`)
  - `server-backups-changed` — an automatic backup (on start, on close, interval, or a Toybox schedule's `scheduled`) finished or failed (`support/auto_backup.rs`)
  - `toybox-timer-state` — the Toybox countdowns running on a server, with their time left, on every start, end or cancel (`support/toybox_scheduler.rs`, `commands/toybox.rs`)
- **One mserve at a time:** a second launch shows the running one's window and ends
  (`app/single_instance.rs`). `npm run tauri dev` shares its app data, so it ends too, with
  a line in the terminal, while an installed mserve runs: quit that one first.
- **Quitting stops servers, it doesn't kill them:** every normal quit goes through
  `confirm_close` → `commands/runtime/quit.rs`: each owned server gets the Stop
  button's stop at once, nothing can start (`support/quit_state.rs`), and mserve
  exits once they have saved and their backups and restores are done. Leftovers
  are force killed after 5 minutes, or at once by "Force quit" (dialog or tray).
  A Windows update install downloads first, then runs the same stop
  (`stop_servers_for_update`) before installing, since the installer ends mserve;
  `resume_after_failed_update` lifts it when the install fails.
  A session ending runs the same quit without a dialog (`app/session_end.rs`):
  Windows is told yes at `WM_QUERYENDSESSION` and is held at `WM_ENDSESSION`
  behind a block reason until mserve exits. It ends each program before asking the
  next, mserve first, so a shutdown canceled there or by a later program still
  leaves the servers stopped and mserve closed. On Linux, SIGTERM, SIGINT and
  SIGHUP start it (a second SIGINT kills at once).
  Adopted servers are left running. A backup cut off by a force quit or a crash
  keeps its `.mserve-backup-incomplete` marker: never listed, removed by the next.
- **Automatic backups run in the backend:** the supervisor triggers the
  `auto_backup` modes (`support/auto_backup.rs`), so they work with the server's
  page closed or the window in the background, like auto-restart. The Toybox's
  announcements, schedules (random fun events and custom buttons included) and
  countdowns run the same way: the supervisor starts
  a scheduler thread per run once the server is online (`support/toybox_scheduler.rs`),
  which reads `.mserve-toybox.json` and ends its countdowns when the run ends.
- **Per-server config lives in `mserve.json`** in each server's directory (RAM,
  flags, provider, java path, backup policy…). The frontend mirrors a subset to
  `localStorage`; the backend owns the file. See `support/mserve_config.rs`.
- **Saves while a JVM runs are staged:** `update_server_settings`, `set_server_rcon`
  and server.properties writes (`write_managed_server_config_file`,
  `apply_server_properties`) check the runtime and, while the server is starting,
  online, stopping or running externally, stage the change in `.mserve-pending.json`
  (result `staged: true`) instead of writing. The other config files go through
  `write_managed_server_config_file` too: whitelist.json saves live, an ops or ban
  list change is sent as `op`/`deop`/`ban`/`pardon`/`ban-ip`/`pardon-ip` with the
  rest staged row by row (`config_files/player_lists.rs`), and any other file is
  staged whole with the hash it was edited from (kept as `<file>.bak` if the
  server changed it since). A save that writes the file follows the same rules for
  what changed on disk since the editor loaded it: list rows merge, any other file
  is kept as `<file>.bak` with a warning (`config_files/disk_changes.rs`). So is a
  staged version that another save replaces without having loaded it. An earlier
  backup is never replaced: the next one is `<file>.2.bak`.
  `start_server_internal` applies the set before it reads
  mserve.json, and a direct save applies it first. The Settings tab shows the
  pending values with a "Pending" badge (`components/pending-settings/`).
- **Settings auto-save, no Save buttons:** server settings, the config-file
  editors and the backup settings sheet save each change through
  `hooks/use-auto-save.ts`: controls at once, typed fields after a pause or on
  blur (player-list rows and backup limits on blur only), never two saves at once,
  status shown by `components/auto-save/auto-save-indicator.tsx` next to the page
  title instead of success toasts. Renaming, moving the folder and swapping the
  jar stay explicit buttons. A save must not lock the fields or overwrite what
  was typed while it ran. New settings use the hook rather than a Save button.
- **RCON is auto-provisioned:** on start, mserve writes `enable-rcon=true` + a
  random port and 24-char password into `server.properties`. The server binds RCON
  like the game port (`server-ip`, or all interfaces), so it is LAN-reachable and
  protected only by that password; mserve connects to the telemetry host (loopback
  by default, `server-ip` when pinned). Telemetry/commands ride RCON + Server-List-Ping.
  Behind the seamless-wake relay (mserve.json `seamless_wake`) the server, RCON
  included, listens on `127.0.0.1` and an internal port for the run, so mserve
  connects there; the relay holds the public port (`ServerRuntime::backend_port`
  vs. `port`). The rewrite is recorded in `.mserve-wake-relay.json` and put back at
  run end, at the next start or app launch, and when the setting is turned off.
  Users can turn this off per server (Settings > Telemetry & RCON, mserve.json `rcon_enabled`):
  mserve then writes `enable-rcon=false` once and never provisions or connects again.
  The README's RCON table lists every feature that depends on it. Keep it current.
- **Java is explicit:** servers store an absolute path to the `java` binary. There
  is intentionally **no bare-`java` fallback** — a missing/incompatible runtime is a
  hard error, surfaced to the user.
- **No em dashes in UI copy:** user-visible text (TS strings/JSX, toasts, help
  topics, and Rust strings that reach the UI such as command errors and `system`
  console lines) never uses `—`. Rewrite with a period, comma, colon, or
  parentheses. En dashes in number ranges (`2–4 GB`) and `–` as an empty-value
  placeholder are fine; code comments are out of scope.
- **Help slides use bullets:** in `components/help/help-topics.tsx`, list-like
  facts go in a slide's `bullets` (2–4 short, scannable fragments), with `body`
  kept for a one-liner or a short lead-in.

## How to find things

- New IPC method? → **add-tauri-command** skill.
- New/extended server provider (Paper/Velocity/…)? → **add-provider** skill.
- Running and watching events/logs? → **run-debug** skill.
- Task templates the user likes to start from live in [docs/ai prompts/](docs/ai%20prompts/);
  they end with "ask questions or protest if something could be implemented better" —
  honor that: push back when you see a better design.
