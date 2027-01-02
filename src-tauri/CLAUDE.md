# src-tauri/CLAUDE.md — Rust backend

Backend-specific guidance. See the root [CLAUDE.md](../CLAUDE.md) for project-wide
conventions (IPC contract, events, release rule).

## Build prerequisites

The playit.gg tunneling feature embeds `playit-agent-core`, which pulls
`rustls` → `ring`. `ring` compiles assembly at build time and needs a C
toolchain on Windows: **clang/LLVM on `aarch64`** (`winget install LLVM.LLVM`,
which puts `clang` on PATH) and **`nasm` on `x86_64`**. Without it `cargo
build`/`check` fails in `ring`'s build script with a `failed to find tool
"clang"` (or `nasm`) error. This is the one non-`rustup` build dependency.

## Entry path

`src/main.rs` (GUI entry, no console) → `src/lib.rs::run()` → `src/app/mod.rs`
(the Tauri builder: registers state, plugins, and the command handler, then runs).

`main.rs` is intentionally thin so Windows doesn't pop a console window; all real
setup is in `app/mod.rs`.

## Module layout

```
src/app/
├── mod.rs            # Tauri builder, managed state, generate_handler!
├── config_types.rs   # mserve.json-shaped structs (MserveProvider, setup/repair/settings payloads)
├── content_types.rs  # scanned content, backups, uploads
├── provider_types.rs # provider versions, Java runtimes
├── runtime_types.rs  # LifecycleState, ServerRuntime, RuntimeState, telemetry + event payloads
├── window.rs         # main window, tray, close handling (app-close-requested, quit progress)
├── single_instance.rs  # one mserve at a time: a second launch ends before any setup
├── session_end.rs    # Windows shutdown/sign-out and Linux SIGTERM start the quit
│                     # (session_end/win.rs, unix.rs)
├── commands/         # #[tauri::command] IPC handlers — the frontend-facing API
│   ├── runtime.rs        background mode, delete_server, shared helpers; runtime/ has start.rs,
│   │                     stop.rs (stop/sleep/restart), force_kill.rs, quit.rs (stops
│   │                     every owned server and waits before mserve exits), console.rs (send
│   │                     command, get_online_players for the players panel,
│   │                     get_gamerules for the Toybox), ip_bans.rs
│   │                     (the panel's ban_player_ip / pardon_player_ip), snapshot.rs,
│   │                     tunnel.rs, launch_args.rs, heap.rs (auto RAM), start_ports.rs,
│   │                     reservation.rs (claiming a directory for a start, and the
│   │                     WakeHandoff a wake carries over) and relay_start.rs (binding
│   │                     the seamless-wake relay and rewriting the files for a run)
│   ├── setup.rs          initialize/import a server; setup/sync.rs syncs & repairs mserve.json,
│   │                     setup/copy.rs gives an imported copy of a server its own id
│   ├── providers.rs      list/resolve provider versions (+ the cached-fetch, Fabric and
│   │                     Forge installer helpers that modrinth.rs/modpack.rs reuse),
│   │                     one file per source in providers/
│   ├── java.rs           detect_java_runtimes; java/candidates.rs lists where to look
│   │                     (registry/PATH/JAVA_HOME scan)
│   ├── java_download.rs   download_java_runtime (+ java-download-progress event)
│   ├── network.rs        firewall port forwarding (per-OS dispatch), local/public IP,
│   │                     default gateway (router address), validate_path, get_system_memory_gb, download_server_jar,
│   │                     verify/discard_downloaded_jar (+ server-jar-download-progress event)
│   ├── networks.rs       networks.json, the whitelisted per-server network files
│   │                     (forwarding.secret, config/paper-global.yml, paper.yml) and the
│   │                     port mserve checks (telemetry_port); both staged while a JVM runs
│   ├── settings.rs       update_server_settings / backup settings, Java + custom flags,
│   │                     default servers root, set/get_server_rcon (RCON opt-out),
│   │                     set_server_sleep_settings and set_server_whitelist_join_prompt
│   │                     (save while the server runs, never staged),
│   │                     settings/seamless_wake.rs (set/get_server_seamless_wake);
│   │                     settings/pending.rs: get/discard_pending_settings, jvm_running,
│   │                     and the apply the start path and direct saves run first
│   ├── backups.rs        create/restore/delete/lock backups, apply retention
│   ├── items.rs          plugin/world/datapack scan, toggle, delete; items/ holds export,
│   │                     upload and world replacement, plus storage.rs (get_disk_space:
│   │                     drive size/free space for the backup limit)
│   ├── config_files.rs   scan/read/write managed config files (whitelist.json, ops.json…);
│   │                     config_files/ has server.properties updates, the server icon,
│   │                     resolve_player_profiles (add a player-list row by name) and
│   │                     player_lists.rs (an ops/ban list saved while running: live
│   │                     commands, the rest staged), and disk_changes.rs (a file changed on
│   │                     disk or staged since it was loaded, networks.rs writes too: rows
│   │                     merge, or a .bak)
│   ├── modrinth.rs       Modrinth search/project/versions/tags, install_modrinth_file
│   ├── modpack.rs        install_modrinth_modpack (.mrpack, + modpack-install-progress)
│   ├── loader_install.rs install_loader_server: runs the Forge installer into a new
│   │                     server's directory (+ the installer/fresh-directory helpers
│   │                     modpack.rs shares)
│   ├── telemetry.rs      get_server_telemetry_history, clear_server_statistics
│   ├── toybox.rs         get/set_server_toybox: the Toybox data (pins) in .mserve-toybox.json;
│   │                     get/set_server_toybox_schedules (announcements, timers, schedules,
│   │                     custom buttons),
│   │                     start_toybox_timer / cancel_toybox_countdown / get_toybox_countdowns
│   ├── playit.rs         playit.gg account: get_playit_status, start_playit_claim, disconnect
│   ├── upnp.rs           UPnP router forwarding: set/get_server_upnp, check_upnp (setup
│   │                     guide), and the per-run map/renew/remove task the start path launches
│   └── navigation.rs     open_server_folder, open_server_path
└── support/          # subsystems & helpers (not directly exposed to the frontend)
    ├── supervisor.rs      per-server lifecycle owner (see below)
    ├── quit_state.rs      whether mserve is quitting (nothing starts then) and which run ends
    │                      a quit still waits for
    ├── telemetry.rs       live sample collection; telemetry/ has one file per source
    │                      (SLP, RCON TPS, sysinfo)
    ├── telemetry_store.rs  SQLite time-series (append + bucket-averaged range query)
    ├── mserve_config.rs   mserve.json read/normalize/write (atomic); provider inference in
    │                      mserve_config/provider.rs, field clean-up in sanitize.rs, the
    │                      hosting choice and whitelist join prompt values in their own files
    ├── server_properties.rs  server.properties read/update (byte-level, keeps the file's
    │                      encoding: UTF-8 or Latin-1); RCON provisioning in
    │                      server_properties/rcon_keys.rs
    ├── file_errors.rs     plain-language read/write errors (permission denied, file in use)
    ├── rcon.rs            hand-rolled Source RCON client; rcon/session.rs is the one
    │                      shared connection per run (RconSession, on ServerRuntime::rcon)
    ├── players.rs         `list` over RCON, ops/whitelist lookup (players panel)
    ├── gamerules.rs       game rule values over RCON for the Toybox (get_gamerules), by either
    │                      name (1.21.11+ snake_case or older camelCase), the one that answers first
    ├── ip_bans.rs         .mserve-ip-bans.json sidecar: who an IP ban mserve made was for, merged
    │                      with banned-ips.json for the players panel's Banned list
    ├── player_profiles.rs  name → canonical name + UUID for the player-list editors: usercache,
    │                      offline UUID (offline server not behind a forwarding proxy), Mojang
    ├── mc_protocol.rs     Minecraft VarInt/String codec, handshake + status packets, PROXY v2 headers
    ├── sleep_listener.rs  sleep-mode wake listener (holds the port, answers pings with the sleeping MOTD
    │                      and server-icon.png as favicon, wakes on join); SleepSettings re-reads the
    │                      sleep fields of mserve.json (supervisor every poll, listener as sleep starts)
    ├── wake_relay.rs      seamless wake (opt-in, Paper/Purpur/Folia): holds the public port for the whole
    │                      run and relays to the server on a loopback port with a PROXY v2 header; holds a
    │                      join made while asleep until the server answers. wake_relay/ has connection.rs
    │                      (one client), server_files.rs (the server.properties + Paper proxy-protocol
    │                      rewrite, its .mserve-wake-relay.json sidecar, the restore, and the user's values
    │                      for anything that reads those files meanwhile), yaml_keys.rs
    │                      and runtime_glue.rs (hooks into the supervisor and sleep listener)
    ├── content_meta.rs    .mserve-content.json provenance sidecar for installed content
    ├── toybox.rs          .mserve-toybox.json sidecar (versioned, unknown keys kept on rewrite): the
    │                      Toybox's pinned actions; toybox/schedules.rs holds the announcements, countdown
    │                      timers and schedules (each entry read alone: one a newer mserve wrote is kept,
    │                      not run), toybox/custom_buttons.rs the custom buttons, stored the same way
    ├── toybox_scheduler.rs  runs those while the server is online: one thread per run, started by the
    │                      supervisor; timing.rs is the pure clock logic (repeats, daily times, DST, no
    │                      backlog, countdown displays), text.rs the tellraw/title/bossbar builders,
    │                      fun.rs the random fun events and buttons.rs a custom button's lines (both
    │                      tested against src/lib/toybox/toybox-command-vectors.json, shared with the
    │                      frontend). Emits toybox-timer-state
    ├── pending_settings.rs  .mserve-pending.json: settings saved while a JVM runs (mserve.json
    │                      keys, server.properties keys, a staged jar in .mserve-pending-jar),
    │                      applied before the next start reads its config; pending_settings/
    │                      files.rs holds staged config files (player list rows merged by
    │                      UUID/name/IP, whole files with a base hash and a .bak on conflict;
    │                      plain file names plus config/paper-global.yml)
    ├── start_times.rs     learned start time (spawn → online, last 5 starts) in the
    │                      .mserve-start-times.json sidecar: the wake kick's "about N seconds"
    ├── download.rs        HTTP client, per-user scratch dir (not /tmp on Linux), verified
    │                      streaming download that removes partial files
    ├── jar_downloads.rs   the wizard's temporary jar downloads (`jar-downloads` scratch dir): intact
    │                      check, delete (both guarded to that folder), 24 h sweep at app start
    ├── gateway.rs         default gateway detection (`route print` on Windows,
    │                      /proc/net/route on Linux), no extra crate
    ├── playit.rs          playit.gg tunneling: REST claim/tunnel + in-process agent
    │                      (set_server_tunnel/get_server_tunnel live in commands/runtime/tunnel.rs;
    │                      emits playit-claim-state + playit-tunnel-state)
    ├── upnp.rs            UPnP (IGD) router port mapping via `igd-next`: leased + renewed,
    │                      CGNAT detection, per-port ownership so a restart's old task can't
    │                      remove the new mapping; emits server-upnp-state
    ├── runtime_io.rs      stream child stdout/stderr → server-output events, stdin writes
    ├── ports.rs           the address a server listens on, port conflicts, OS bind check
    ├── proxy_config.rs    the address and port a proxy listens on, from velocity.toml or
    │                      BungeeCord's config.yml
    ├── process.rs         OS process plumbing (port→PID kill); process/lifetime.rs ties a
    │                      server to the app (job object / process groups, Unix signal handlers)
    ├── backups.rs         backup creation; backups/ has restore, retention, sources, metadata
    │                      and worlds.rs (world containers: a backup keeps their worlds in
    │                      `mserve-world-container/`, a restore puts them where the server looks.
    │                      A container outside the server folder may be shared, so a restore
    │                      writes only the server's level folder, `_nether` and `_the_end` there
    │                      and reports the rest, `skippedWorlds`.
    │                      Worlds in subfolders (a `level-name` of `maps/survival` with its
    │                      `_nether`/`_the_end`, a plugin's `maps/arena`) are copied to the same
    │                      relative path and listed in the metadata's `level_worlds`. A restore
    │                      is refused when a folder it replaces holds worlds the backup lacks.
    │                      A level mserve can't copy (absolute, `..`) fails a worlds backup)
    ├── auto_backup.rs     automatic backups the supervisor triggers (on start/close,
    │                      interval); emits server-backups-changed
    ├── auto_ram.rs        auto RAM (`ram_mode: "auto"`): the one heap estimate, system
    │                      cap, elastic -Xms/-Xmx + G1 uncommit flags (get_auto_ram_plan
    │                      in commands/runtime/heap.rs exposes it); auto_ram/learning.rs
    │                      moves the cap from the last run's GC log (learning/gc_log.rs,
    │                      `logs/mserve-gc.log`) and heap OOMs, kept in .mserve-auto-ram.json.
    │                      Worked out before the start's claim, saved after it (commit_lesson)
    ├── jvm_options.rs     the JVM options a start really uses: typed flags, @argfiles,
    │                      -XX:VMOptionsFile= and Java's environment variables
    ├── scan.rs            enumerate worlds/plugins/datapacks
    ├── items.rs           move items between active/inactive folders
    ├── world_folders.rs   where the server keeps its worlds: world container (launch flags,
    │                      bukkit.yml, paper-global.yml) + the level name (launch flags, then
    │                      level-name). world_folders/subfolders.rs finds worlds up to two
    │                      folders deep and says which are live: archive-like folder names,
    │                      names another world has, worlds behind links or outside the server are
    │                      not backed up (the Backups tab names them). A world in a subfolder
    │                      is listed by its relative path; it can be exported and deleted, but
    │                      not deactivated or uploaded over
    ├── core.rs            platform helpers (no_window_command, home_dir, file moves), `replace_file`
    │                      (atomic temp file + rename, use it for user config files)
    ├── testkit.rs         test-only fake Minecraft server (SLP + RCON), cfg(test)
    ├── linux_firewall.rs  firewalld/ufw wrappers via pkexec (cfg(linux))
    └── windows_firewall.rs  netsh wrappers (cfg(windows))
```

Larger modules are split into `foo.rs` + `foo/*.rs`. The parent keeps the main
entry points and re-exports the children (`pub(in crate::app) use child::*;`), so callers
still write `foo::thing`. Keep that glob for children that hold commands:
`generate_handler!` also needs the hidden macro next to each one. Items only siblings use
are `pub(super)`, and test fixtures shared between children go in `foo/test_support.rs`.

## Adding / registering a command

1. Write `#[tauri::command] fn my_command(...) -> Result<T, String>` in the right
   `commands/*.rs` (group by domain, not alphabetically).
2. Make it reachable through the `commands` module (modules are re-exported; follow
   the sibling functions in that file).
3. **Register it in the `generate_handler![…]` list at the end of `app/mod.rs`** (in `run()`) —
   this is the step that's easy to forget; an unregistered command fails at runtime
   with "command not found", not at compile time.
4. Frontend side: `invoke('my_command', { camelCaseArgs })`. See the
   **add-tauri-command** skill for the full walkthrough.

## State model

```rust
// Defined in app/runtime_types.rs, managed via .manage() in app/mod.rs,
// injected as State<RuntimeState>.
struct RuntimeState { processes: Arc<Mutex<HashMap<String, ServerRuntime>>> }
```

- The map is **keyed by the server's directory path** (not its id), so an imported
  server re-using a directory resolves to the same runtime.
- `ServerRuntime` holds the `Child`, stdin, pid, `LifecycleState`, an stderr tail
  ring-buffer, the run's `RconSession`, port/proxy flags, the latest `TelemetrySample`,
  and a monotonic `generation: u64`.
- **RCON goes through the session:** every RCON user (telemetry, players panel,
  console, whitelist reload, stop) clones `runtime.rcon` under the brief lock and
  calls `command` / `run` / `query` on it afterwards, instead of connecting itself
  (each connection is a logged connect/disconnect on the server). `query` is for
  repeatable reads and reconnects once when the connection breaks; `command` and
  `run` send again only when a held connection proved dead before any reply.
  Telemetry uses `try_query`, so the supervisor skips a TPS reading rather than
  wait behind another caller. The session is closed at run end, and a new run
  gets a fresh one.
- **Locking invariant:** holds of the `processes` mutex are *brief* — snapshot,
  mutate, emit, release. The long-running poll/telemetry loop lives in the
  supervisor thread and does **not** hold the lock while sleeping or doing I/O.
- **`generation` token** guards against a stale supervisor (from a previous
  start/restart) overwriting state after a new one has taken over.

## Subsystems worth knowing

- **session end** (`session_end/win.rs`): a hidden top-level window on the main
  thread holds the block reason, and every window of that thread is subclassed,
  so tao never sees a `WM_ENDSESSION` while there is work to save (its handling
  tears the event loop down, which aborts a release build mid-quit). Shutdown
  level 0x3FF puts mserve ahead of the server processes (0x280). Tests send the
  messages to their own windows only; never broadcast them. On Linux the signal
  handler (`support/process/lifetime.rs`) only records the signal.

- **supervisor** (`support/supervisor.rs`): one thread per started/adopted server.
  Owns lifecycle — watches the child for exit, probes the TCP port to flip
  `starting → online`, drives telemetry sampling cadence (~1s starting, ~5s online),
  and emits `server-runtime-state` + `server-telemetry`. A stop (button,
  restart, sleep, console, schedule, quit) gets `STOP_LIMIT` (5 minutes) before
  force-kill, with a `system` line after 30s; Force Kill works meanwhile and
  calls off a waiting restart. Anything that waits for a stop must outlast that
  limit. It also triggers the automatic backups: on start (starting →
  online), on close (after a graceful stop, crash or sleep, never a force-kill)
  and on an interval while online, reading the modes from mserve.json each time.
  A world is never copied while its server boots: a start waits for the backup slot,
  a backup that meets a claimed start runs after it (`is_booting` in `auto_backup.rs`).
  Once a run is online it starts the run's Toybox scheduler (`toybox_scheduler.rs`).
  The loop is in `supervisor.rs`; `supervisor/run_end.rs` handles an exit or sleep,
  `decisions.rs` the pure state choices, `auto_restart.rs` the relaunch.
- **telemetry** (`support/telemetry.rs`): builds a `TelemetrySample` from three
  sources — Server-List-Ping (online/players/version/MOTD, works for proxies),
  RCON TPS (`/tps` for Paper, `/tickquery` for the TickQuery plugin, else
  unsupported — detection is cached in `TpsCommandState`), and `sysinfo` (CPU/RAM).
  Missing sources are simply omitted, never faked.
- **telemetry_store** (`support/telemetry_store.rs`): SQLite (`telemetry.db` in app
  data dir), single mutex-guarded connection. Appends samples, prunes to 30 days,
  and `query_range()` returns bucket-averaged points for charting.

## Conventions

- **Errors:** commands return `Result<T, String>`. For non-critical paths
  (telemetry, best-effort cleanup) prefer `.ok()` / `.unwrap_or_default()` over
  propagating — a failed metric must never crash a start.
- **Serde:** boundary structs use `#[serde(rename_all = "camelCase")]`; serialized
  enums (lifecycle, etc.) use `kebab-case`. Match the existing derive on neighbors.
- **Processes:** spawn through `core::no_window_command()` so no console window
  flashes on Windows.
- **Paths:** canonicalize (the code uses `dunce` to avoid UNC weirdness) and
  validate that a resolved path stays under its expected root before touching files
  (traversal guard) — see `scan.rs` / `items.rs`.
- **Idempotent writes:** read → compare → write only on change (e.g. RCON
  provisioning in `server_properties.rs`).
- Run `cargo fmt` and `cargo clippy` before considering a backend change done.
  CI (and the `pre-push` hook) fail on `cargo fmt --check` and on
  `cargo clippy --all-targets -- -D warnings`.
- **Slow work off the main thread:** synchronous `#[tauri::command]`s run on the
  main thread. A command that spawns processes, probes ports, talks RCON, or waits
  must be `async` and wrap that work in `spawn_blocking` (see `run_blocking` in
  `commands.rs`).
- **Downloads:** go through `support/download.rs` (`http_client`, `download_to_file`,
  `scratch_dir`). Pass the provider's published hash as a `Checksum` whenever there is
  one, and never stage files under a bare `std::env::temp_dir()`.
