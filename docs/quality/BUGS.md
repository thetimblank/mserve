# Known bugs

**Reproduce a bug before you fix it.** Anyone can log a bug here at any time, also one
only seen in the code. But no fix starts until the bug was made to happen: a test that
fails on the unfixed code, or the real thing (Java, a server, the app). Say in the entry
how it was reproduced. If it can't be reproduced, don't fix it: set its status to
`cannot-reproduce` and note what was tried.

Found by the `bug-hunt` audit. Entries are ranked by severity at the time they
were recorded. `confirmed` means the bug was reproduced; `likely` means it follows
clearly from the code but was not run.

Severity: `critical` (data loss, security, crash in a main path), `high` (wrong
results in common use), `medium` (edge cases, error paths), `low` (rare and harmless).

## BUG-001 [high] [confirmed] server.properties editor can't save when featured keys are missing, and writes wrong defaults when it does
- Where: src/components/server-config-file-editor/properties-config.ts:102 (createServerPropertiesContent), src/components/server-config-file-editor/utils.ts:83 (parsePropertyNumber)
- What happens: the save loop rewrites every featured property from `values`, which only holds keys already in the file. The definitions' `defaultValue` is never used. A missing key arrives as `''`:
  - enums (`gamemode`, `difficulty`) throw "must be one of the supported options";
  - `server-port` becomes `Number('') = 0` and throws "Server port must be between 1 and 65535" (hidden below Advanced, so most users can't fix it);
  - `max-players`, `view-distance` and `spawn-protection` are written as `0`;
  - `online-mode` and `white-list` are written as `false`. **`online-mode=false` turns off player authentication.**

  The error only shows in `EditorError` at the bottom of the page, and the sticky "unsaved changes" toast stays, so from the user's side Save does nothing. This is a likely root cause of the README reports "config files saving doesn't work (no changes)", "command block setting didn't save" and "white-list turning wasn't on".
- Trigger: `initialize_server` creates `server.properties` containing only `motd=<name>` (src-tauri/src/app/commands/setup.rs:158 → ensure_default_motd). Before the first start, open server.properties, toggle Whitelist and click Save. Or open any file that has `gamemode`, `difficulty` and `server-port` but no `online-mode` and save it.
- How to confirm: reproduced with a scratch Vitest probe. `motd=x` plus toggling white-list throws "Gamemode must be one of the supported options." A file with only `motd`, `gamemode=survival`, `difficulty=easy` and `server-port=25565` saves as `max-players=0`, `view-distance=0`, `spawn-protection=0`, `online-mode=false`.
- Suggested test: in properties-config.test.ts, `createServerPropertiesContent` on a motd-only map with `white-list: 'true'` must not throw and must not emit keys that weren't present, or must emit each property's `defaultValue`. Assert `online-mode` is never written as `false` unless the user set it.
- Status: fixed in fix/bug-001 (#67). A blank featured field is now "not set": it is left out when the file lacks the key, and kept blank when the file has it empty. Covered by the `(BUG-001)` tests in src/components/server-config-file-editor/properties-config.test.ts, chiefly "saves a whitelist toggle on a fresh motd-only file" and "does not invent 0 or false for missing numeric and boolean keys, so online-mode is never turned off".

## BUG-002 [high] [confirmed] Pre-1.14 servers (numeric gamemode/difficulty) can never save server.properties
- Where: src/components/server-config-file-editor/properties-config.ts:133 (enum branch of createServerPropertiesContent); enum options in src/lib/server-config-files.ts:121-145
- What happens: Minecraft before 1.14 (Forge 1.12.2, 1.7.10 modpacks) writes `gamemode=0` and `difficulty=1`. Those values aren't enum options, so every save throws "Gamemode must be one of the supported options." This happens whatever field the user changed. If the user re-picks "Survival" to get past it, `gamemode=survival` is written, which a 1.12 server doesn't parse. This fits the Forge whitelist report in the README.
- Trigger: import a 1.12.2 Forge server, tick Whitelist and save.
- How to confirm: reproduced with the same Vitest probe. `gamemode=0\ndifficulty=1\n…` plus a white-list edit throws.
- Suggested test: round-trip `gamemode=0\ndifficulty=1` with an unrelated edit and assert that both values are preserved as written.
- Status: fixed in fix/bug-002 (tests: "keeps a pre-1.14 numeric gamemode/difficulty as written when saving an unrelated edit (BUG-002)", "shows a numeric gamemode/difficulty as its named option and saves a new pick as a number (BUG-002)", "keeps an unrecognized enum value the user did not touch instead of refusing to save (BUG-002)" in src/components/server-config-file-editor/properties-config.test.ts)

## BUG-003 [high] [confirmed] Starting a server wipes a server.properties that isn't valid UTF-8
- Where: src-tauri/src/app/support/server_properties.rs:60 (ensure_rcon_enabled), :92 (apply_properties `fs::read_to_string(..).unwrap_or_default()`); called from src-tauri/src/app/commands/runtime.rs:771
- What happens: for a non-UTF-8 file, `read_property` returns `None` for every key, so `needs_write` is true. `apply_properties` then reads `""` and writes a file containing only the four RCON keys. level-name, seed, port, whitelist and online-mode are all lost, and the server regenerates defaults, possibly a new world. `ensure_default_motd` (:187) already guards against exactly this case. `ensure_rcon_enabled`, `set_server_port` and `apply_server_properties` do not.
- Trigger: a server.properties saved as ANSI/ISO-8859-1 (for example `level-name=Café` written by an old tool or editor), then Start.
- How to confirm: Confirmed 2026-12-12: scratch test wrote the latin1 fixture (`level-name=Café`, `online-mode`, `white-list`) and called `ensure_rcon_enabled`. The file came back with only `enable-rcon`, `rcon.port`, `rcon.password` and `broadcast-rcon-to-ops`.
- Suggested test: the latin1 fixture through `ensure_rcon_enabled` and `apply_properties` keeps its original bytes, or the call returns Err. It must never truncate the file.
- Status: fixed in fix/bug-003. `apply_properties` now edits the file as bytes: untouched lines keep their exact bytes and encoding, and written lines are plain ASCII (`\uXXXX` for anything else), so a Latin-1 file is edited, not refused or truncated. The config editor reads a Latin-1 file as Latin-1 and saves it back in the same encoding. A UTF-16 file (which Minecraft can't read either) is refused untouched with a plain explanation. Read/write failures from missing permission or another program holding the file get plain-language messages (support/file_errors.rs). Tests: server_properties::tests (`ensure_rcon_enabled_keeps_every_byte_of_a_latin1_file`, `set_server_port_changes_only_its_line_in_a_latin1_file`, `a_utf16_file_is_refused_and_left_untouched`, line ending/BOM/continuation cases), config_files::tests (`apply_edits_a_latin1_file_without_touching_other_lines`, `the_editor_round_trips_a_latin1_server_properties`), file_errors::tests.

## BUG-004 [high] [confirmed] Auto RAM plus a custom GC flag makes the JVM refuse to start
- Where: src-tauri/src/app/support/auto_ram.rs:298 (HeapSettings::jvm_args); src-tauri/src/app/commands/runtime.rs:194 (resolve_server_start_args)
- What happens: in auto RAM mode on Java 12+, the heap args always include `-XX:+UseG1GC -XX:G1PeriodicGCInterval=60000`. The user's custom JVM flags are added after them unchanged. If those select another collector (`-XX:+UseZGC`, `-XX:+UseShenandoahGC`, `-XX:+UseParallelGC`), HotSpot exits with "Multiple garbage collectors selected".
- Trigger: `ram_mode: "auto"`, a Java 17/21 runtime, and `custom_flags: ["-XX:+UseZGC"]`. The repo's own tests use ZGC as a typical custom flag (runtime.rs:1814).
- How to confirm: Confirmed 2026-12-12: `resolve_server_start_args` with an auto heap on Java 21 plus `-XX:+UseZGC` gave `-Xmx3G -Xms1G -XX:+UseG1GC -XX:G1PeriodicGCInterval=60000 -XX:+UseZGC -jar …`. `java -XX:+UseG1GC -XX:+UseZGC -version` exits with "Multiple garbage collectors selected".
- Suggested test: auto heap plus a custom `-XX:+Use*GC` flag (other than G1) produces neither `-XX:+UseG1GC` nor the G1 periodic flag.
- Status: fixed in fix/bug-004 (tests: `auto_heap_leaves_out_g1_when_extra_flags_pick_another_collector`, `auto_heap_keeps_uncommit_when_extra_flags_pick_g1` in src-tauri/src/app/commands/runtime.rs; `auto_heap_with_a_custom_gc_flag_passes_only_that_collector` in src-tauri/src/app/commands/runtime/characterization_tests.rs)

## BUG-005 [high] [confirmed] 32-bit and 64-bit Java can't be told apart, and the 32-bit one is picked first
- Where: src-tauri/src/app/commands/java.rs:408 (inspect_java_candidate), :477 (sort); JavaRuntimeInfo in src-tauri/src/app/mod.rs; src/lib/java-runtime-service.ts:34 (resolveJavaRuntimeForRequirement), :55 (sort)
- What happens: architecture is never recorded, even though the `release` file it already reads has `OS_ARCH`. Within a major version, runtimes are sorted by path. `C:\Program Files (x86)\…` sorts before `C:\Program Files\…` because a space sorts before `\`. `runtimes.find(major === best)` therefore returns the 32-bit JRE, which can't reserve a multi-GB heap, and the start fails ("Could not reserve enough space for object heap"). The UI lists both entries identically. This is the README bug "64 bit vs 32 bit java detection".
- Trigger: Java 8 installed as both x86 and x64 (common with Oracle JRE 8), then create or start a server that needs Java 8.
- How to confirm: Confirmed 2026-12-12: both sorts put the x86 path first. Rust's byte order does, and so does the frontend's `localeCompare` (Node ICU: `'C:\\Program Files (x86)\\…'.localeCompare('C:\\Program Files\\…') === -1`). `JavaRuntimeInfo` has no arch field, so nothing distinguishes the two entries. Not run against a real dual install.
- Suggested test: in java-runtime-service.test.ts, given two runtimes of the same major (one under `Program Files (x86)`), `resolveJavaRuntimeForRequirement` prefers the 64-bit one once an `arch` field exists.
- Status: fixed in fix/bug-005 (tests: java.rs `release_file_yields_version_and_normalized_arch`, `normalize_java_arch_maps_jdk_spellings`, `sort_puts_64_bit_before_32_bit_within_a_major`; java-runtime-service.test.ts `prefers the 64-bit runtime over a 32-bit one of the same major`, `orders a 64-bit runtime before a 32-bit one of the same major`)

## BUG-006 [high] [confirmed] A restore permanently deletes plugins/, mods/ and config/ that the safety snapshot didn't capture
- Where: src-tauri/src/app/support/backups.rs:692 (restore_backup_contents) vs :229 (backup_source_paths, which uses the *current* scope); src-tauri/src/app/commands/backups.rs:123
- What happens: the restore runs `remove_dir_all` on `plugins`, `mods` and `config`, and overwrites ops, whitelist and server.properties, whenever the backup contains them. The `pre_restore` snapshot only copies the current backup scope, which defaults to worlds only. The current plugins and mod configs are deleted outright: not sent to the trash and not in any backup.
- Trigger: take a backup with scope worlds+plugins, switch the scope back to worlds, install a new plugin, then restore the older backup.
- How to confirm: Confirmed 2026-12-12: scratch test replaying the restore command body (scope `["worlds"]`, backup holding `plugins/A.jar`, server holding `plugins/B.jar`). The restore returned `Ok(["worlds", "plugins"])` and `B.jar` existed nowhere afterwards, not even in the pre_restore snapshot.
- Suggested test: the pre-restore snapshot covers every scope item the selected backup will overwrite (the union of the current scope and the backup's contents).
- Status: fixed in fix/bug-006. The pre_restore snapshot now copies the union of the current scope and everything the selected backup will replace (by its on-disk layout), plus any same-named world folder the world scan misses. Covered by `pre_restore_snapshot_covers_everything_the_restore_overwrites` and `pre_restore_snapshot_captures_world_folders_the_scan_does_not_recognize` in src-tauri/src/app/support/backups.rs.

## BUG-007 [medium] [confirmed] Restoring a backup is refused when the server currently has nothing to back up
- Where: src-tauri/src/app/commands/backups.rs:123 → src-tauri/src/app/support/backups.rs:71 (snapshot_then_retain) → :279 (ensure_backup_fits, `size == 0` returns Err)
- What happens: the mandatory pre_restore snapshot fails with "Nothing to back up", so the restore never runs. This happens in exactly the situation where a restore is needed most. It also fails if the current contents exceed the storage limit.
- Trigger: scope `["worlds"]` and the world folder deleted (or deactivated into `inactive/worlds`), then restore any backup.
- How to confirm: Confirmed 2026-12-12: same scratch test with no `world/` on disk. The restore returned `Err("Nothing to back up: the selected backup contents are empty.")`.
- Suggested test: restore succeeds (skipping the empty safety snapshot) when the current scope is empty.
- Status: fixed in fix/bug-007 (tests: `restore_skips_the_snapshot_when_nothing_it_replaces_exists`, `restore_skips_the_snapshot_when_the_replaced_folders_are_empty`, `restore_still_snapshots_empty_files_it_replaces`). Follow-up: a restore refused by the storage limit now explains why, in fix/restore-limit-message.

## BUG-008 [medium] [confirmed] Stop or Force Kill during a sleep transition parks the server in Sleeping, and a force-kill still runs the on-close backup
- Where: src-tauri/src/app/commands/runtime.rs:1022 (mark_stopping), :1054 (stop_server_blocking), force_kill_server_blocking (~1277); src-tauri/src/app/support/supervisor.rs:84 (terminal_state), :553
- What happens: `sleep_requested` is set by `sleep_server_blocking` (runtime.rs:1170) or the idle timer (supervisor.rs:722), and only cleared once the exit has been handled. Stop, Force Kill and a console `stop` never clear it, and `terminal_state` gives it priority over `requested`. The server lands in `Sleeping`, the wake listener takes the port, and the server boots again on the next join even though the user asked for Offline. The sleep branch also calls `run_auto_backup(OnClose)` without checking `force_killed`, which contradicts CLAUDE.md ("never a force-kill").
- Trigger: click Sleep (or let the idle timer fire), then click Stop or Force Kill before the JVM exits (within about 10s).
- How to confirm: Confirmed 2026-12-12: `terminal_state(true, true, Some(0))` returns `Sleeping`. The only write of `sleep_requested = false` is supervisor.rs:434, inside the sleep branch. The sleep branch (supervisor.rs:~553) calls `run_auto_backup(OnClose)` with no `force_killed` check. The full Stop-during-sleep sequence was not run against the fake server.
- Suggested test: after a stop or force-kill request, `terminal_state` for that runtime is Offline. A supervisor-level test with the fake server asserts no on-close backup after a force-kill.
- Status: fixed in fix/bug-008 (covered by runtime characterization_tests.rs "mark_stopping_cancels_a_pending_sleep_request", "mark_sleeping_stops_with_the_sleep_request_set"; supervisor characterization_tests.rs "force_killed_exit_skips_the_on_close_backup_even_into_sleep")

## BUG-009 [medium] [confirmed] whitelist.json / ops.json / ban-list edits made while the server runs are ignored, then overwritten
- Where: src/pages/server/server-settings-panel.tsx:254 (these files are deliberately left out of LOCKED_SECTION_IDS); save path src/components/server-config-file-editor/use-managed-config-file.ts:73; src-tauri/src/app/commands/config_files.rs (write only)
- What happens: a running server keeps these lists in memory. mserve writes the file, shows "saved", and never sends `whitelist reload` (no occurrence in the repo). The edit doesn't take effect, and the next in-game `/whitelist add`, `/op` or `/ban` writes the in-memory list back over it. Part of the README "saving the whitelist file didn't work".
- Trigger: with the server online, add a player to whitelist.json and save. They still can't join. Run `/whitelist add X` and the saved row disappears.
- How to confirm: Confirmed 2026-12-12 against a real Paper 26.2 (build 48): with the server running, `whitelist.json` was overwritten on disk with one entry. `whitelist list` then said "There are no whitelisted players", and `whitelist add Notch` rewrote the file with only Notch. `whitelist reload` appears nowhere in the repo.
- Suggested test: after saving whitelist.json while online, the backend sends `whitelist reload` over RCON. Alternatively, ops and ban-list sections are locked while the server runs.
- Status: fixed in fix/bug-009 (saving whitelist.json sends `whitelist reload`; ops and ban lists lock while the server runs. Tests: config_files.rs `saving_the_whitelist_of_a_running_server_reloads_it_through_the_console`, `saving_the_whitelist_of_an_external_server_reloads_it_over_rcon`, `a_whitelist_the_running_server_could_not_reload_is_saved_and_reported`, `a_server_that_does_not_know_the_reload_command_gets_a_warning`, `saving_sends_nothing_when_the_server_is_down_or_the_file_is_not_the_whitelist`; server-config-files.test.ts "locks the ops and ban lists, which a running server writes back over a saved edit (BUG-009)", "keeps the whitelist editable, since saving it makes the running server reload it")

## BUG-010 [medium] [confirmed] The "unsaved changes" toast outlives the config editor and can save past the running-server lock
- Where: src/components/server-config-file-editor/use-unsaved-changes-toast.tsx:28 (effect has no unmount cleanup); src/components/server-config-file-editor/use-managed-config-file.ts:74 (save closes over `isLocked`)
- What happens: the toast has infinite duration, can't be dismissed, and is never dismissed on unmount. Switching section or tab leaves it on screen. "Reset" then targets an unmounted component and does nothing, so the toast can't be cleared. If the user then starts the server and clicks "Save file", the stale `save` (captured with `isLocked=false`) writes server.properties while the server runs. That bypasses LOCKED_SECTION_IDS, and the running server later overwrites the file.
- Trigger: edit server.properties, switch to another settings section, start the server, then click "Save file" in the leftover toast.
- How to confirm: Confirmed 2026-12-12: renderHook of `useUnsavedChangesToast` with `isDirty: true`, then unmount. The toast was shown once and `toast.dismiss` was called 0 times. SettingsLayout renders only the displayed section, so switching sections does unmount the editor, and `write_managed_config_file` has no running-server check.
- Suggested test: the same RTL test, asserting dismiss on unmount (compare server-list-settings-section.tsx:145, which does this).
- Status: fixed in fix/bug-010 (covered by use-unsaved-changes-toast.test.tsx: "dismisses the unsaved-changes toast when the editor unmounts", "dismisses the old toast when the toast id changes")

## BUG-011 [medium] [confirmed] Double-clicking "Create server" runs creation twice into the same folder
- Where: src/pages/create-server/CreateServerContext.tsx:347 (createServer); button at src/pages/create-server/slides/SlideReview.tsx:44
- What happens: `createServer` doesn't check `isSubmitting` on entry and only sets it after `await invoke('validate_path', …)`. During that await the button is still enabled. A second click also sees "folder doesn't exist", so two modpack, Forge-installer or jar-download + `initialize_server` runs race into the same directory.
- Trigger: double-click "Create server".
- How to confirm: Confirmed 2026-12-12: rendered `CreateServerProvider` (vanilla jar path) with `validate_path` held on a deferred promise, then called `createServer()` twice. `initialize_server` was invoked 2 times. The backend partly guards the installer paths (`install_into_fresh_directory` refuses a non-empty folder), but the plain-jar path and an empty-folder race are not covered.
- Suggested test: the same, asserting a single invocation (an in-flight ref guard at the top of createServer).
- Status: fixed in fix/bug-011 (test: CreateServerContext.test.tsx "runs only once when clicked twice while the folder check is pending (BUG-011)")

## BUG-012 [medium] [confirmed] Datapacks always go to world/datapacks and ignore level-name
- Where: src-tauri/src/app/support/items.rs:28 (item_roots); src-tauri/src/app/support/scan.rs:309 (list_datapacks); src-tauri/src/app/commands/modrinth.rs:545 (Modrinth datapack install)
- What happens: `level-name` is never read anywhere in the backend. With `level-name=survival`, uploads, toggles, the scan and Modrinth installs all use `world/datapacks`. The server never loads that folder, the real datapacks don't appear in the list, and an upload can create a stray `world/` folder. The install still reports success.
- Trigger: any server whose level-name isn't `world`. Upload or install a datapack.
- How to confirm: Confirmed 2026-12-12: `upload_server_item_blocking` for a datapack with `level-name=survival` wrote to `world/datapacks/pack.zip`, and `survival/datapacks/` was never created.
- Suggested test: item_roots / list_datapacks with `level-name=survival` resolve to `survival/datapacks`.
- Status: fixed in fix/bug-012 (tests: items.rs `datapack_roots_follow_level_name`, `a_level_name_outside_the_server_folder_falls_back_to_world`, `toggling_a_datapack_moves_it_out_of_the_level_name_world`; scan.rs `datapacks_are_listed_from_the_level_name_world`; server_properties.rs `unescape_reverses_escape`; server-item-list.test.tsx "opens a datapack at the path the scan reported, which follows level-name")

## BUG-013 [medium] [confirmed] Starting a server right after launch offers a Java download even though Java is installed
- Where: src/data/java-download.tsx:233 (useServerJavaResolver, uses `runtimes` but never `isLoading`); src/data/java-runtimes.tsx (starts with `runtimes: []`, `isLoading: true`)
- What happens: detection runs `java -version` on every candidate and takes a few seconds. Until it finishes, a server without a pinned Java resolves as "missing" and `ensureJava(recommendedMajor)` prompts for a download. Accepting downloads a duplicate Temurin. Cancelling drops the start. Network start-all throws "No Java runtime available".
- Trigger: launch the app and click Serve on a server card, dashboard tile or network start-all within the first few seconds.
- How to confirm: Confirmed 2026-12-12: rendered `useServerJavaResolver` inside `JavaDownloadProvider` with `useJavaRuntimes` mocked to `{ runtimes: [], isLoading: true }`. Resolving a Paper 1.21.4 server opened the "Java 21 is required … mserve can download the Eclipse Temurin build" dialog.
- Suggested test: the same, asserting the resolver waits for detection before resolving.
- Status: fixed in fix/bug-013. Start sites now await the Java detection in flight (`waitForRuntimes` in src/data/java-runtimes.tsx) before resolving, in `useServerJavaResolver` and the detail page's `acquireJava`. Covered by `useServerJavaResolver > waits for startup Java detection instead of offering a download` in src/data/java-download.test.tsx.

## BUG-014 [medium] [likely] A reassigned port is written to server.properties and mserve.json for proxies, which never read server.properties
- Where: src-tauri/src/app/commands/runtime.rs:708 (port reassignment), :757 (persist via set_server_port + patch_mserve_json)
- What happens: when the configured port is held by another active managed server, the start picks the next free port and persists it without checking `is_proxy`. Velocity and BungeeCord bind from velocity.toml or config.yml, so the proxy still binds the old port (and crashes on the conflict, or comes up there). Meanwhile `mserve.json`'s `telemetry_port` now names the new port, so later starts probe the wrong port and sit in `starting`. A stray server.properties also appears in the proxy folder.
- Trigger: a proxy and a backend both at port 25565 on the same host. Start the backend, then start the proxy.
- How to confirm: run that sequence. mserve.json becomes 25566, `server.properties` appears in the proxy dir, and the proxy never reaches online. Re-checked 2026-12-12 by reading, not run: runtime.rs:757 calls `set_server_port` and `patch_mserve_json` whenever `server_port != configured_port`, with no `is_proxy` check. `apply_properties` creates server.properties when it is missing.
  Traced again 2026-12-12, still not run (the start path needs a Tauri `AppHandle`, and the `tauri/test` feature isn't enabled). Nothing in the backend writes a proxy's own bind: `velocity.toml` appears only in config_files.rs's editable-file list. The frontend writes Velocity's `bind` only from the network's `basePort` (network-schema.ts `getProxyBind`), never from the reassigned port. The new runtime entry carries the reassigned `server_port`, so the readiness probe targets 25566 while Velocity tries 25565. `detect_default_telemetry_port` reads `server-port` from server.properties, so the stray file also drives later port detection for the proxy. Only the proxy-started-second order triggers it.
- Suggested test: start-arg resolution for a proxy with a claimed port either refuses or patches the proxy's own bind config, and never writes server.properties.
- Status: fixed in fix/bug-014. A proxy whose port is claimed by another running server is no longer moved: the start is refused with a message to change the port in velocity.toml / config.yml, so server.properties and mserve.json are left alone. Covered by `a_proxy_start_on_a_claimed_port_is_refused_instead_of_reassigned` and `a_game_server_moves_to_the_next_free_port_when_its_port_is_claimed` in src-tauri/src/app/commands/runtime/characterization_tests.rs.

## BUG-015 [medium] [confirmed] Re-downloading an installed Java major breaks every server pinned to it
- Where: src-tauri/src/app/commands/java_download.rs:236 (staging + swap), :265 (replace_install_dir)
- What happens: `temurin-<major>/` is replaced wholesale. Adoptium's top folder carries the patch version (`jdk-21.0.5+11-jre` → `jdk-21.0.8+9-jre`). Servers whose `java_installation` pins the old absolute `…/temurin-21/jdk-21.0.5+11-jre/bin/java` now point at a missing file, and the start fails to spawn, because there is intentionally no fallback.
- Trigger: the Java guide lets the user download a major that's already installed (src/pages/java-guide/Slide3.tsx). Do that after Temurin ships a new patch.
- How to confirm: Confirmed 2026-12-12: scratch test of `replace_install_dir` with `temurin-21/jdk-21.0.5+11-jre/bin/java.exe` pinned and a staged `jdk-21.0.8+9-jre`. After the swap the pinned path no longer exists. Slide3 offers every major's download button without checking what is installed.
- Suggested test: after a re-download, pinned paths under the managed root are rewritten (or the inner folder name is kept stable).
- Status: fixed in fix/bug-015. A re-download keeps the installed runtime's folder name (the staged `jdk-21.0.8+9-jre` is renamed to the existing `jdk-21.0.5+11-jre`), so pinned paths keep working. Covered by `redownload_keeps_pinned_java_path_working`, `redownload_keeps_pinned_path_despite_stray_files` and `first_download_keeps_the_vendor_folder_name` in src-tauri/src/app/commands/java_download.rs.

## BUG-016 [medium] [confirmed] Repairing mserve.json gives the server a new id, which orphans network membership and open routes
- Where: src-tauri/src/app/commands/setup.rs:354 (`generate_server_id` when there is no valid existing config; RepairMserveJsonPayload in src-tauri/src/app/mod.rs:72 has no id); src/data/servers.tsx:457 (sync adopts `config.id`)
- What happens: after the repair dialog rebuilds a missing or corrupt mserve.json, the store switches the server to a fresh UUID. Network members and `proxyServerId` still reference the old id ("A member server no longer exists"), `/servers/<oldId>` stops resolving, and update-check entries are orphaned.
- Trigger: delete or corrupt mserve.json for a server that belongs to a network, restart the app, and complete the repair dialog.
- How to confirm: Confirmed 2026-12-12: `repair_server_mserve_json` on a directory whose mserve.json was corrupt (`{ "id": "original-id", broken`) returned a fresh id (`srv-1797…`). `mapSyncedConfigToServer` copies `config.id` onto the store entry, so the server's id changes.
- Suggested test: `repair_server_mserve_json` with a supplied id keeps it. The frontend passes `server.id` in the repair payload.
- Status: fixed in fix/bug-016. The repair payload carries the server's id and the backend keeps it (then the readable old id, then a new one). Covered by `repair_keeps_the_supplied_id_when_mserve_json_is_corrupt`, `repair_keeps_the_supplied_id_when_mserve_json_is_missing` and `repair_without_a_supplied_id_keeps_the_readable_existing_id` in src-tauri/src/app/commands/setup.rs, and "keeps the server id when mserve.json is rebuilt through the repair dialog" in src/data/servers-disk-sync.test.tsx.

## BUG-017 [medium] [confirmed] Uploading a world zip with a top-level folder nests it one level too deep
- Where: src-tauri/src/app/commands/items.rs:128 (upload_server_item_blocking) → src-tauri/src/app/support/backups.rs:841 (extract_zip_to_directory)
- What happens: the zip is extracted as-is into `<zip name>/`. Most downloaded maps contain `MyMap/level.dat`, so the result is `<name>/MyMap/level.dat`. `list_worlds` doesn't detect it, so it never shows up and can't be removed from the UI. If the zip is named `world.zip`, the existing `world/` is sent to the trash and replaced with a folder the server can't load, so a fresh world is generated.
- Trigger: upload `world.zip` whose single root entry is `world/level.dat`.
- How to confirm: Confirmed 2026-12-12: `extract_zip_to_directory` of a `world.zip` whose root is `world/level.dat` produced `world/world/level.dat`, and no `world/level.dat`.
- Suggested test: when every entry shares one top-level directory that contains level.dat, it is flattened.
- Status: fixed in fix/bug-017. World upload now works out the zip layout from its entry names: `level.dat` at the top, or one folder holding it, installs one world named after the zip; world folders side by side (`world`, `world_nether`, `world_the_end`, each with a level.dat or a DIM-1/DIM1 folder) are each installed at the server root under their own name; one wrapper folder around either is looked through, and `__MACOSX`, loose files and folders that are not worlds are ignored. A zip with no world at all is refused with an error describing the expected layout. Before uploading a world, the UI calls `preview_server_item_upload` and asks the user to confirm when existing worlds would be replaced. Each replaced item is trashed from its own path and the new one moved in right after; if any step fails, new items are removed and old ones restored from the trash (or the error says they are in the trash). `extract_zip_to_directory` is unchanged, so backup restore extracts as before. Tests in src-tauri/src/app/commands/items.rs: "world_zip_with_one_top_level_world_folder_is_flattened", "flattened_world_takes_the_zip_name_and_ignores_macos_metadata_and_loose_files", "world_zip_with_level_dat_at_its_root_is_extracted_as_is", "split_world_zip_installs_each_dimension_folder_at_the_server_root", "split_world_zip_inside_one_wrapper_folder_is_installed_the_same_way", "world_zip_with_no_recognizable_world_is_refused", "world_zip_leaves_out_folders_that_are_not_worlds", "replacing_trashes_the_old_item_from_its_original_path", "a_failed_install_restores_every_replaced_item_from_the_trash", "a_failed_install_says_where_an_unrestorable_old_item_is", "preview_lists_the_worlds_a_split_zip_installs_and_the_ones_it_replaces", "preview_names_a_single_world_after_the_zip_or_folder", "preview_refuses_a_zip_with_no_world", "upload_clears_a_staging_folder_left_by_an_interrupted_upload"; in src/components/server-item-list.test.tsx: "asks before a split world zip replaces the live world, and Cancel installs nothing", "uploads once the replacement is confirmed", "drops the question and replaces nothing when the server starts meanwhile", "uploads without asking when nothing would be replaced".

## BUG-018 [low] [confirmed] Legacy MOTD formatting carries from line 1 into line 2, but the preview and alignment assume it resets
- Where: src/lib/motd-format.ts:258 (getStoredMotdValue), parseMotdPreviewLines / applyMotdAlignment (~:586-620)
- What happens: both lines are stored as one value joined by a literal `\n`. Minecraft parses it as one legacy string, so a color or decoration active at the end of line 1 continues into line 2. The preview renders line 2 from the base style. Centered or right-aligned padding is measured with the wrong width (for example bold), and `§n`/`§m` underline or strike the padding. This is the README item "Add &r at end of the first line".
- Trigger: line 1 `§aHello`, line 2 `World`. The preview shows default-colored "World"; in game it's green.
- How to confirm: Confirmed 2026-12-12 (preview side): `parseMotdPreviewLines('§aHello\nWorld','legacy')` gives line 1 color `#55ff55` and line 2 no color. `getStoredMotdValue` stores `\u00A7aHello\nWorld` with no `§r` before the `\n`. The in-game carry-over was not checked with a client; it matches the README report.
- Suggested test: `getStoredMotdValue('§aHello\nWorld','legacy')` emits `§r` before `\n`, and `getEditableMotdValue` strips it on load.
- Status: fixed in fix/bug-018. A first line with a `§` code is stored with `§r` before the break, which is removed again on load. Covered by "resets formatting with §r before the line break so line 1 does not carry into line 2", "strips the line-break §r on load so the editor round-trips unchanged" and "leaves no style active at the end of stored line 1, matching the line 2 preview" in src/lib/motd-format.test.ts.

## BUG-019 [low] [confirmed] Update check reads an imported server's Minecraft version as a build number
- Where: src/lib/server-update-service.ts:68 (parseVersionParts default branch), :214 (same-family build comparison); src-tauri/src/app/support/mserve_config.rs:234 (default_provider_for_file sets provider_version to the inferred MC version)
- What happens: on import, `paper-1.21-50.jar` gives `provider_version = "1.21"`, and `Number("1.21")` = 1.21 is treated as the build. Any real build of the same family looks newer, so the server is offered an "update" to the build it already runs. An empty provider_version gives `Number('') = 0`, with the same false positive. Three-part versions give NaN, which becomes null, so real same-family updates are never offered.
- Trigger: import a Paper server whose jar name contains a two-part MC version, then run the update check.
- How to confirm: Confirmed 2026-12-12: `checkServerJarUpdate` for an imported `paper-26.2-48.jar` (`provider_version: '26.2'`, `minecraft_version: '26.2'`), with build 48 as the latest, returned `update-available` with "26.2 (build 26.2) -> 26.2 (build 48)": an update to the build the server already runs. Minecraft's year-based versions (`26.1`, `26.2`) are two-part, so every Paper import of a current version now hits this. The repo's own e2e cache holds `paper-26.2-48.jar`. Consider raising the severity.
- Suggested test: the same, expecting a non-update. Only `^\d+$` counts as a build.
- Status: fixed in fix/bug-019. Only an all-digit `provider_version` counts as a build now, and a server on the latest version with no known build gets "build unknown" (no update offer, no "Up to date."). Tests in src/lib/server-update-service.test.ts: "does not read an imported MC version as a build number", "does not read an empty provider_version as build 0" (paper and bungeecord), "still offers a newer Minecraft version to an import with no known build".

## BUG-020 [low] [confirmed] `minecraft:stop` typed in the console is treated as an unrequested exit and triggers auto-restart
- Where: src-tauri/src/app/commands/runtime.rs:985 (is_stop_command); the frontend `isStopCommand` mirror has the same gap
- What happens: only a bare `stop` / `end` / `shutdown` marks the stop as requested. `minecraft:stop` exits with code 0 but `requested=false`, so `maybe_auto_restart` restarts the server 5s later when auto-restart is on.
- Trigger: auto-restart enabled, type `minecraft:stop` in the terminal.
- How to confirm: Confirmed 2026-12-12: `is_stop_command("minecraft:stop", &["stop"], false)` returns false, and the frontend `isStopCommand` compares the whole word the same way. A real Paper 26.2 server given `minecraft:stop` on its console shut down cleanly with exit code 0, which counts as an unrequested exit.
- Suggested test: that assertion returns true (strip a `minecraft:` namespace).
- Status: fixed in fix/bug-020 (tests: `bukkit_servers_also_stop_on_a_namespaced_stop`, `vanilla_and_modded_servers_ignore_a_namespaced_stop`, `stop_matching_ignores_case_slashes_and_padding`, `console_commands_are_sent_without_slashes_or_padding`, `stop_commands_are_sent_in_the_providers_spelling`, `stop_commands_are_matched_with_namespace_or_slash` and `proxy_detection_and_shutdown_commands_by_provider_name` in src-tauri; the `isStopCommand` cases in src/pages/server/server-utils.test.ts)

## BUG-021 [low] [likely] Start can reap an already-exited child and replace the runtime without a terminal event
- Where: src-tauri/src/app/commands/runtime.rs:687 (already-running check via `child.try_wait()`), :736
- What happens: if the JVM exited but the supervisor hasn't polled yet (up to 1s while starting, 5s while online), the start's `try_wait` reaps it and overwrites the entry. The old supervisor exits on the generation mismatch. As a result there is no crashed/offline event, no on-close backup, and no `release_child_from_app_lifetime` (on Linux the pgid stays tracked).
- Trigger: Force Kill, then Start within the poll interval. (The crash trigger isn't reachable from the UI: Start is offered only for `offline`/`crashed`/`sleeping` (`canStartStatus`), and the UI learns of a crash only from the supervisor's own event. But `forceKillServer` in src/lib/server-controls.ts sets `offline` as soon as `force_kill_server` returns, which happens right after `child.kill()` and before the supervisor reaps.)
- How to confirm: read the code. A supervisor test with the fake server can interleave the exit and a start. Re-checked 2026-12-12 by reading, not run: on `try_wait() == Some(_)` the start path falls through to `guard.insert` with a new generation. The old supervisor then hits `Phase1::Stop => return` (supervisor.rs:505), so no terminal event, no on-close backup, and no `release_child_from_app_lifetime`.
  Traced again 2026-12-12, still not run (no mock `AppHandle` available). In the force-kill path the missing event and backup do no harm: the UI is already `offline`, and `force_killed` skips the backup anyway. The real effect is on Linux: the old pgid stays in the exit-hook list, and on app exit it is SIGKILLed even though that PID may have been reused. Restart is not affected: restart_server waits for `child.is_none()`, which only the supervisor sets.
- Suggested test: when `try_wait` returns `Some`, the start returns "still shutting down" instead of replacing the entry.
- Status: fixed in fix/bug-021 (tests: start_refuses_an_exited_child_its_supervisor_has_not_reaped, start_waits_for_the_supervisor_to_reap_an_exited_child)

## BUG-022 [low] [confirmed] Forge argfile selection takes the first directory entry, not the installed version
- Where: src-tauri/src/app/commands/runtime.rs:61 (resolve_launch_argfile)
- What happens: the first `fs::read_dir` entry under `libraries/net/minecraftforge/forge/` that has `win_args.txt` / `unix_args.txt` wins. After an in-place Forge reinstall or upgrade, NTFS's name order typically picks the older loader version. Linux order is unspecified.
- Trigger: two Forge version directories under libraries/.
- How to confirm: Confirmed 2026-12-12: with `1.20.1-47.2.0` and `1.20.1-47.3.0` both holding `win_args.txt` and mserve.json at 47.3.0, `resolve_launch_argfile` returned `@libraries\net\minecraftforge\forge\1.20.1-47.2.0\win_args.txt` (Windows/NTFS).
- Suggested test: with two versions present, the newest (or the one matching mserve.json's provider_version) is chosen.
- Status: fixed in fix/bug-022 (tests: argfile_picks_the_newest_installed_loader_version, argfile_ranks_a_neoforge_release_above_its_beta)

## BUG-023 [low] [likely] The Forge/NeoForge installer runs with no timeout or cancellation
- Where: src-tauri/src/app/commands/loader_install.rs:68 (run_loader_installer, `.output()`)
- What happens: the installer downloads libraries itself. A stalled connection or a hung JVM blocks the spawn_blocking task, and the create-server wizard or modpack install, forever. Fresh-directory cleanup only runs after the call returns.
- Trigger: network stall during Forge library download.
- How to confirm: point the installer at a blocked maven host. The command never resolves. Re-checked 2026-12-12 by reading: loader_install.rs `run_loader_installer` calls `.output()` with no timeout and no kill path. Not run against a stalled host.
  Premise weakened 2026-12-12: NeoForge's installer (neoforged/LegacyInstaller `DownloadUtils.getConnection`) sets `setConnectTimeout(5000)` and `setReadTimeout(5000)` on every connection, so a stalled download fails after 5s instead of hanging. LegacyInstaller is a fork of Forge's installer and keeps its package, so Forge most likely does the same, but Forge's source couldn't be fetched to check. What's left is a hung JVM or processor step, with no known trigger. Consider lowering this to a hardening item.
- Suggested test: n/a (integration). Wrap with a wait-timeout and kill.
- Status: fixed in fix/bug-023 (loader_install tests `hung_installer_is_stopped_after_the_timeout`, `hung_installer_timeout_still_cleans_up_the_fresh_directory`, `failed_installer_reports_its_last_output_lines`)

## BUG-024 [low] [confirmed] NeoForge installer and Purpur jars are downloaded without the published checksum
- Where: src-tauri/src/app/commands/modpack.rs:210 (NeoForge installer passes `None`); src-tauri/src/app/commands/providers.rs (resolve_purpur sets no hash)
- What happens: contradicts src-tauri/CLAUDE.md ("Pass the provider's published hash as a Checksum whenever there is one"). NeoForge's Maven publishes `.sha1`/`.sha256` (the Forge path already uses them), and Purpur's API publishes an md5 per build.
- Trigger: any NeoForge modpack or Purpur server creation.
- How to confirm: Confirmed 2026-12-12: modpack.rs:218 passes `None` for the NeoForge installer, and `resolve_purpur` sets `sha256: None, sha1: None`. Both sources publish hashes: `…/neoforge-21.1.77-installer.jar.sha1` returns 200, and the Purpur API returns `"md5"` per build. Note that `Checksum` has no Md5 variant yet.
- Suggested test: the resolved Purpur provider carries a checksum, and the NeoForge installer download passes one.
- Status: fixed in fix/bug-024 (tests: providers::tests::resolved_purpur_build_carries_the_published_md5, resolved_purpur_build_skips_a_missing_or_malformed_md5, neoforge_installer_carries_the_published_sha1, neoforge_installer_without_a_published_sha1_has_none; network::tests::jar_download_verifies_an_md5_when_it_is_the_only_hash, jar_download_prefers_the_strongest_published_hash; download::tests::hashers_produce_lowercase_hex; jar-download-service.test.ts "passes the md5 Purpur publishes on to the verified download")

## BUG-025 [low] [confirmed] Elevated Windows firewall setup reports success when earlier rules failed
- Where: src-tauri/src/app/support/windows_firewall.rs:110 (forward_port_windows_firewall_elevated)
- What happens: the 8 netsh calls are joined with ` & ` under `cmd /c`, so the exit code reflects only the last `add` (UDP out). A failed TCP-inbound `add` still returns Ok with all four rule names.
- Trigger: any netsh add failure other than the last.
- How to confirm: Confirmed 2026-12-12: `cmd /d /c "dir C:\no_such_dir >nul 2>&1 & echo ok >nul"` exits 0 even though the first command failed, so only the last command's exit code reaches `$proc.ExitCode`. Not run elevated with a real failing `netsh add`.
- Suggested test: n/a (Windows-only shell). Chain the adds with `&&`, or check each rule afterwards.
- Status: fixed in fix/bug-025 (tests: windows_firewall::tests::elevated_chain_fails_when_an_earlier_add_fails, elevated_chain_fails_when_the_first_add_fails, elevated_chain_succeeds_when_every_add_succeeds_even_if_deletes_fail, elevated_script_fails_when_an_earlier_add_fails, elevated_script_succeeds_when_every_add_succeeds)

## BUG-026 [low] [confirmed] Backup path guard accepts the `.backups` root itself
- Where: src-tauri/src/app/commands/backups.rs:14 (resolve_backup_inside_root, `starts_with` is true for equal paths)
- What happens: `delete_server_backup` with `backupDirectory = <server>/.backups` would trash every backup, locked ones included. The current UI only passes real backup folders, so this is a latent guard gap.
- Trigger: an IPC call with the root path.
- How to confirm: Confirmed 2026-12-12: `resolve_backup_inside_root(dir, "<dir>/.backups")` returned `Ok(<dir>\.backups)`.
- Suggested test: that call returns Err.
- Status: fixed in fix/bug-026 (src-tauri/src/app/commands/backups.rs tests: rejects_the_backup_root_itself, rejects_a_folder_nested_inside_a_backup, rejects_a_folder_outside_the_backup_root, accepts_a_backup_folder_directly_under_the_backup_root)

## BUG-027 [low] [confirmed] `--nogui` recovery drops nogui entirely instead of trying the bare `nogui` spelling
- Where: src/lib/server-start-recovery.ts:126 (strip-and-retry), src/lib/server-flags-service.ts:15 (stripNoguiFlags)
- What happens: on an "unrecognized option" boot failure, both `--nogui` and `nogui` are removed. A Forge build that rejects `--nogui` but accepts `nogui` (the spelling Forge's own run.bat/run.sh use) restarts with no nogui at all, and the server GUI window opens. Related to the README item "fix --nogui not working forge".
- Trigger: a Forge server whose launcher rejects `--nogui`.
- How to confirm: run that Forge server with `--nogui` and then with `nogui`. Re-checked 2026-12-12: the code half is confirmed. A scratch test of `recoverFromBootCrash` with `['--nogui']` persisted `customFlags: []` and never tried `nogui`. The premise that some Forge build rejects `--nogui` but accepts `nogui` is NOT verified: no Forge server was available, and vanilla's own parser (which modern Forge hands off to) accepts both spellings. Confirm with a real Forge build before fixing.
  Confirmed 2026-12-12 on a real launcher, not Forge: the e2e cache's `paper-1.10.2.jar` (CraftBukkit's joptsimple `Main`) given `--nogui` exits at once with `SEVERE: nogui is not a recognized option`. Given bare `nogui` it boots to "Done". That error line matches `isNoguiUnsupportedError`, and `--nogui` is the default `custom_flags` for every new non-proxy server (CreateServerContext.tsx, mserve-server-mapper.ts), so recovery fires for any server on this launcher generation and drops nogui entirely. Retrying with bare `nogui` would have worked. Not checked: whether the server GUI window then opens. A hidden-window launch of the no-nogui run showed no main window, which isn't conclusive. Forge itself is still unverified.
- Suggested test: in server-start-recovery.test.ts, a nogui failure with `['--nogui']` retries with `['nogui']` first.
- Status: fixed in fix/bug-027 (server-start-recovery.test.ts: "retries an unsupported --nogui as bare nogui first, then drops it if that fails too", "tries bare nogui at most once even if the server still lists --nogui")

## BUG-028 [low] [confirmed] Editing enable-rcon / broadcast-rcon-to-ops is accepted, then silently reverted on next start
- Where: src-tauri/src/app/support/server_properties.rs:60 (ensure_rcon_enabled forces both); src-tauri/src/app/commands/config_files.rs:125 (APPLY_ALLOWED_KEYS includes broadcast-rcon-to-ops); Advanced section of the server.properties editor
- What happens: RCON is mserve-managed (by design, per CLAUDE.md), but the editor lets the user change these keys and reports success. The next start undoes it. This is the README report "rcon not being disabled".
- Trigger: set `enable-rcon=false` in the editor, save, then start.
- How to confirm: Confirmed 2026-12-12: a server.properties saved with `enable-rcon=false` and `broadcast-rcon-to-ops=true` came back as `enable-rcon=true` and `broadcast-rcon-to-ops=false` after `ensure_rcon_enabled` (the start path). The Advanced section lists every non-featured key, the RCON keys included, as editable.
- Suggested test: the editor renders managed RCON keys read-only, or the save rejects them with an explanation.
- Status: fixed in fix/bug-028. While mserve manages RCON the keys are read-only, with a note that links to a new per-server "Let mserve use RCON" setting (Settings > RCON, mserve.json `rcon_enabled`). Turning it off writes `enable-rcon=false`, stops mserve provisioning or connecting, unlocks the keys, and shows what stops working under the option. Toggle tests: `turning_rcon_off_turns_it_off_in_server_properties_once`, `turning_rcon_off_without_server_properties_creates_nothing`, `rcon_off_survives_a_settings_rewrite` in src-tauri/src/app/commands/settings.rs; `with_rcon_turned_off_the_rcon_keys_save_as_edited` in config_files.rs; `rcon_stays_on_unless_turned_off` in mserve_config.rs; src/pages/server/rcon-settings-section.test.tsx; "lets the RCON keys be edited once RCON is turned off for the server" in server-properties-editor.test.tsx. Read-only tests: `the_editor_keeps_the_rcon_keys_mserve_forces_on_start_and_says_so`, `the_editor_saves_a_file_mserve_has_not_provisioned_yet`, `apply_refuses_rcon_values_mserve_would_revert_on_start` in src-tauri/src/app/commands/config_files.rs; `ensure_rcon_enabled_writes_every_managed_property_value` in src-tauri/src/app/support/server_properties.rs; "shows the RCON keys mserve forces on start as read-only, with an explanation" in src/components/server-config-file-editor/server-properties-editor.test.tsx; "keeps the RCON keys mserve manages as the file has them, ignoring edits (BUG-028)" in properties-config.test.ts)

## BUG-029 [low] [not a bug] Java download progress misses early progress events
- Where: src/data/java-download.tsx:107 (startDownload invokes before the `java-download-progress` listener is attached; listener effect at :126)
- What happens: the listener is attached in an effect after `phase: 'downloading'` renders, and `listen()` is async. Events emitted before then are dropped, so on fast downloads the bar sits near 0% until done.
- Trigger: a fast or cached Java download.
- How to confirm: log event receipt timestamps against the invoke call.
- Suggested test: subscribe at provider mount, or await `listen` before invoking.
- Status: closed (not a bug, 2026-12-12). Each `java-download-progress` event carries the absolute `progress`, not a delta, so a dropped early event is corrected by the next one, and the bar cannot "sit near 0% until done". The backend also makes the Adoptium API lookup (a network round trip) before its first emit, which gives `listen()` time to attach. At most the initial 0% event is lost, which is harmless.

## BUG-030 [low] [confirmed] A world folder without level.dat is backed up but never restored
- Where: src-tauri/src/app/support/backups.rs:211 (backup_world_paths, via scan.rs list_worlds, which accepts `world`/`world_nether`/`world_the_end` by name) vs :513 (list_backup_worlds, which needs a level.dat); used by restore_backup_contents (:691) and detect_backup_contents (:528)
- What happens: the snapshot copies a world folder picked up by its name, but restore and content detection only accept folders that contain a level.dat. Such a world is silently left out of a restore, and a backup holding only that world is refused with "Selected backup has no restorable contents."
- Trigger: a `world_nether` or `world_the_end` folder with no level.dat (for example a vanilla-layout leftover, or a folder copied in by hand), backed up and then restored. Bukkit-style dimension folders normally have their own level.dat, so this is rare.
- How to confirm: Confirmed 2026-12-12 by `world_without_level_dat_is_backed_up_but_never_restored_current_behaviour_possible_bug` in src-tauri/src/app/support/backups/characterization_tests.rs.
- Suggested test: flip that test. Restore brings the folder back, or the snapshot skips it with the same rule restore uses.
- Status: fixed in fix/bug-030 (covered by `world_without_level_dat_is_backed_up_and_restored`, `detect_contents_counts_worlds_by_the_snapshot_rule` and `restore_skips_a_folder_without_level_dat_that_is_not_a_world_name` in src-tauri/src/app/support/backups/characterization_tests.rs)

## BUG-031 [low] [confirmed] Port reassignment can hand out an already-claimed 65535
- Where: src-tauri/src/app/commands/runtime.rs:393 (find_next_available_port, the `port < u16::MAX` loop bound)
- What happens: the search stops at 65535 without checking whether it is in use, so when every port from the start port up to 65535 is claimed it returns a claimed port. Two managed servers then share it.
- Trigger: managed servers active on every port from the search start up to 65535. The start path searches from 25565, so this needs 40,000 active servers, or a future caller that searches from a high start port.
- How to confirm: Confirmed 2026-12-12 by `next_available_port_returns_a_claimed_65535_current_behaviour_possible_bug` in src-tauri/src/app/commands/runtime/characterization_tests.rs.
- Suggested test: flip that test. Exhausting the range returns an error (or None) instead of a claimed port.
- Status: fixed in fix/bug-031 (covered by `next_available_port_returns_none_when_every_port_up_to_65535_is_claimed` and `next_available_port_skips_active_ports_on_any_host`)

## BUG-032 [medium] [likely] velocity.toml editor writes 0/false or refuses to save when featured keys are missing
- Where: src/components/server-config-file-editor/toml-config.ts:150 (featured-property loop), src/components/server-config-file-editor/utils.ts:83 (parsePropertyNumber turns `''` into `0`)
- What happens: the same pattern as BUG-001. A featured key absent from velocity.toml reaches the save loop as `''`: numbers are written as `0` (`show-max-players = 0`), booleans as `false`, and an enum throws "must be one of the supported options", so Save appears to do nothing.
- Trigger: a velocity.toml missing one of the featured keys (hand-trimmed, or from an older Velocity that lacked a newer key), then open it in the editor and save.
- How to confirm: not run. Follows from the code: `currentValue` defaults to `''` and the number/boolean/enum branches never check for a blank value.
- Suggested test: in a toml-config test, save a velocity.toml lacking `show-max-players` and a boolean featured key with no edits, and assert neither is written as `0`/`false` and the save doesn't throw.
- Status: fixed in fix/bug-032 (tests: "saves a file missing featured keys without writing 0 or false for them (BUG-032)", "adds nothing to a minimal file saved with no edits (BUG-032)", "still writes a missing featured key the user set explicitly (BUG-032)", "does not refuse to save when a featured enum key is missing (BUG-032)" in src/components/server-config-file-editor/config-editors.test.ts)

## BUG-033 [medium] [confirmed] Clearing a featured server.properties field that had a value saves it blank with no error
- Where: src/components/server-config-file-editor/properties-config.ts:137 (blank-value branch of createServerPropertiesContent)
- What happens: since the BUG-001 fix, a blank featured field is "not set". If the key exists in the file, the blank is kept and written as `key=` without validation, even when the file held a real value. Clearing `server-port=25570` saves `server-port=` with no error, and a cleared `max-players` or `view-distance` saves blank too. The validation only ever runs on non-blank input.
- Trigger: open a server.properties that has `server-port=25570`, clear the field, click Save.
- How to confirm: Confirmed 2026-12-15: scratch Vitest test. Loading `server-port=25570` and `max-players=20`, clearing both and building the file gave `server-port=` and `max-players=` with no error.
- Suggested test: save a file with `server-port=25570` after clearing the field and assert it throws the port validation error (or keeps `25570`). Skip validation only when the file's own value was also blank.
- Status: fixed in fix/bug-033-062 (tests: "refuses to save a cleared number or enum that had a value (BUG-033)", "still saves cleared text fields as blank (BUG-033)" in src/components/server-config-file-editor/properties-config.test.ts, "names the cleared field and writes nothing" in src/components/server-config-file-editor/server-properties-editor.test.tsx)

## BUG-034 [high] [confirmed] A missing online-mode / white-list key shows as off, and toggling it can write online-mode=false
- Where: src/components/server-config-file-editor/property-field.tsx:53 (boolean checkbox `checked={value === 'true'}`); boolean defaults in src/lib/server-config-files.ts
- What happens: a featured boolean whose key is missing from server.properties renders an unchecked checkbox. The server treats a missing `online-mode` as `true`. A user who ticks it on and off again (or saves after touching it) writes `online-mode=false`, which turns off player authentication. The same applies to `white-list` and other booleans whose server default is `true`.
- Trigger: a fresh server.properties without `online-mode` (for example the motd-only file `initialize_server` writes). The Online mode checkbox shows off.
- How to confirm: Confirmed 2026-12-15: rendered the server.properties editor on a file without `online-mode` (Advanced level). The checkbox was unchecked although the server treats the missing key as on. Ticking it on and off and clicking Save wrote `online-mode=false`. Only `online-mode` is affected: it is the one featured server.properties boolean whose default is `true`. `white-list` defaults to off, so its unchecked box is right. The field is hidden below the Advanced level, and a save that never touches it leaves the key out.
- Suggested test: render a boolean property with value `''` and a `defaultValue` of `true`; assert the checkbox shows checked, and that saving without a real change never writes `online-mode=false`.
- Status: fixed in fix/bug-034 (tests: "shows a missing boolean as the server default", "leaves a missing boolean out when it is toggled back to the default", "saves a missing boolean the user turned off" in src/components/server-config-file-editor/server-properties-editor.test.tsx)

## BUG-035 [low] [confirmed] Sleeping-server MOTD formatting carries from line 1 into line 2
- Where: src/lib/motd-format.ts:299 (getStoredLiteralMotdValue adds no `§r`); src-tauri/src/app/support/mc_protocol.rs:161 (build_status_response_json sends `sleep_motd` as one legacy string)
- What happens: the same carry-over as BUG-018, for the MOTD shown while a server sleeps. `sleep_motd` from mserve.json is joined with `\n` and nothing resets line 1's color or decoration, so it carries into line 2 in the client's server list while the preview shows line 2 unstyled.
- Trigger: set a two-line sleeping MOTD whose first line ends in a color, let the server go to sleep, view it in the client's server list.
- How to confirm: Confirmed 2026-12-15: scratch Vitest test. `getStoredLiteralMotdValue('§aHello\nWorld')` returns the text with no `§r`, while the preview of the same value shows line 2 without a color. `build_status_response_json` sends it as one `text` string. The carry-over in the client was not checked, as with BUG-018.
- Suggested test: `getStoredLiteralMotdValue('§aHello\nWorld')` emits `§r` before `\n` (mirroring the BUG-018 tests).
- Status: fixed in fix/bug-035-036 (tests: "status_response_resets_motd_formatting_at_the_line_break" in src-tauri/src/app/support/mc_protocol.rs). The `§r` is added where the status response is built, not in the stored value, so MOTDs saved before the fix are covered too.

## BUG-036 [low] [confirmed] MiniMessage (Velocity) MOTD preview resets tags at each line, but the game keeps them open
- Where: src/lib/motd-format.ts:510 (parseMiniMessagePreviewLine parses each line from the default style)
- What happens: tags left open at the end of line 1 still apply to line 2 in game. `<red>Hello\nWorld` should show "World" in red, but the preview shows it in the default color.
- Trigger: a Velocity server with a MiniMessage MOTD whose first line opens a tag it doesn't close.
- How to confirm: Confirmed 2026-12-15: the preview half by scratch test. `parseMotdPreviewLines('<red>Hello\nWorld', 'minimessage')` gives line 1 `#ff5555` and line 2 no color. That the game keeps the tag open rests on MiniMessage treating a newline as plain text inside the tag; it was not checked with a client.
- Suggested test: preview `<red>Hello\nWorld` and assert line 2 is red; or, if the game does reset at newlines, document that and close this as not a bug.
- Status: fixed in fix/bug-035-036 (tests: "carry into line 2 of the preview", "do not carry once they are closed or reset", "count toward the width and padding of line 2 when aligning" and "leave legacy line 2 starting from the base style" in src/lib/motd-format.test.ts). MiniMessage's own parser test `testDoubleNewLine` confirms that a tag stays open across newlines.

## BUG-037 [low] [confirmed] A garbage collector set in an @argfile or JAVA_TOOL_OPTIONS still gets auto RAM's G1 flags
- Where: src-tauri/src/app/commands/runtime.rs:196 (selects_non_g1_collector only inspects the custom JVM flags as typed), :209 (resolve_server_start_args)
- What happens: the BUG-004 fix drops the G1 flags only when a custom flag itself picks another collector. A collector chosen inside a user-supplied argfile (`@user_jvm_args.txt` containing `-XX:+UseZGC`) or in the `JAVA_TOOL_OPTIONS` environment variable is not seen, so the JVM again gets two collectors and refuses to start.
- Trigger: auto RAM on Java 12+, custom flags `@user_jvm_args.txt` where that file contains `-XX:+UseZGC`.
- How to confirm: Confirmed 2026-12-15: with `@user_jvm_args.txt` holding `-XX:+UseZGC`, `resolve_server_start_args` gave `-Xmx3G -Xms768M -XX:+UseG1GC -XX:G1PeriodicGCInterval=60000 @user_jvm_args.txt -jar server.jar`. A real `java` run with those GC args and that argfile exits with "Multiple garbage collectors selected". `JAVA_TOOL_OPTIONS` was not tried.
- Suggested test: with a temp argfile containing `-XX:+UseZGC` passed as a custom flag, the start args contain no `-XX:+UseG1GC`.
- Status: fixed in fix/bug-037 (tests: auto_heap_leaves_out_g1_when_an_argfile_picks_another_collector, auto_heap_leaves_out_g1_when_the_forge_argfile_picks_another_collector, auto_heap_leaves_out_g1_when_the_environment_picks_another_collector, auto_heap_keeps_g1_for_collectors_java_never_sees)

## BUG-038 [medium] [likely] A server.properties saved as ISO-8859-1 starts without RCON and with the default port read
- Where: src-tauri/src/app/support/server_properties.rs:183 (read_property), :252 (apply_properties, which since BUG-003 refuses non-UTF-8 files)
- What happens: Minecraft accepts a server.properties in ISO-8859-1, but mserve reads only UTF-8. Since the BUG-003 fix the file is no longer wiped, but every start now skips RCON setup (a `system` console line says so), so live stats and console commands stay off until the user re-saves the file as UTF-8. `read_property` also treats the unreadable file as "no value", so `server-port` falls back to 25565 and `server-ip` is ignored by telemetry, the sleep listener and the auto port detection.
- Trigger: a server.properties containing a non-ASCII character saved as ISO-8859-1 (for example a MOTD with `é` written by an older tool), then Start.
- How to confirm: Does not reproduce, checked 2026-12-15. The final BUG-003 fix reads a non-UTF-8 file as ISO-8859-1. A scratch test on a Latin-1 file (`motd=Café`, `server-port=25570`, `server-ip=10.0.0.5`) read both values back, and `ensure_rcon_enabled` added the RCON keys and kept the `0xE9` byte.
- Suggested test: a Latin-1 file with `server-port=25570` reads back `25570`, and ensure_rcon_enabled writes the RCON keys while keeping every other byte and the file's encoding. One shared reader for read_property and apply_properties that falls back to ISO-8859-1 and writes back in the same encoding.
- Status: fixed in fix/bug-003 (tests: `ensure_rcon_enabled_keeps_every_byte_of_a_latin1_file` and `the_editor_round_trips_a_latin1_server_properties`)

## BUG-039 [low] [confirmed] server.properties is rewritten in place, so a crash or full disk mid-write can leave it partial or empty
- Where: src-tauri/src/app/support/server_properties.rs:269 (apply_properties `fs::write`)
- What happens: `fs::write` truncates the file and then writes the new contents. If the app is killed, the machine loses power or the disk fills during that write, server.properties is left empty or cut off, with the same effect BUG-003 had (the server regenerates defaults on next start).
- Trigger: interrupt the write, or a disk with no free space when mserve updates the RCON keys on start.
- How to confirm: Confirmed 2026-12-15: a thread reading server.properties while `apply_properties` rewrote it 2000 times saw an empty or partial file in 718 of 26,795 reads. A crash inside that window leaves the file that way. The crash itself was not staged. mserve.json already avoids this with a temp file and rename (mserve_config.rs). The editor save in config_files.rs (`write_managed_server_config_file_blocking`) also uses a plain `fs::write`.
- Suggested test: write through a temp file in the same directory and rename it over the original; assert that a failed write leaves the original byte-for-byte intact.
- Status: fixed in fix/bug-039 (tests: `an_update_never_writes_into_the_existing_file`, `a_file_held_open_by_another_program_is_reported_as_in_use_and_left_unchanged` in src-tauri/src/app/support/server_properties.rs; `a_save_never_writes_into_the_existing_file` in src-tauri/src/app/commands/config_files.rs; the `replace_file_*` tests and `concurrent_replaces_never_mix_or_fail` in src-tauri/src/app/support/core.rs)

## BUG-040 [low] [confirmed] The free-port search treats a port as taken on any host, but the claim check compares per host
- Where: src-tauri/src/app/commands/runtime.rs:413 (find_next_available_port), :431 (is_port_claimed)
- What happens: `is_port_claimed` decides whether a reassignment is needed by comparing host and port, while `find_next_available_port` skips a port if any managed server on any host uses it. A port that is free on this server's host can be skipped, and near 65535 the search can report "No free port is available" when one is.
- Trigger: two managed servers pinned to different `server-ip` values, one of them holding the port the other's search would pick.
- How to confirm: Confirmed 2026-12-15: with servers active on 127.0.0.1:25565 and 10.0.0.2:25566, the search returned 25567 although `is_port_claimed` says 25566 is free on 127.0.0.1. With only 10.0.0.2:65535 active, a search from 65535 returned None. Take care with the fix: a server with no `server-ip` listens on every interface but is tracked as 127.0.0.1, so skipping the port on every host is the safer of the two rules, and `is_port_claimed` can miss a real conflict.
- Suggested test: with a server active on 10.0.0.2:25566, a search for host 10.0.0.3 starting at 25566 returns 25566.
- Status: fixed in fix/bug-040-041 (tests: `an_unpinned_server_conflicts_with_its_port_on_every_address`, `next_available_port_keeps_a_port_used_on_another_pinned_address` in src-tauri/src/app/commands/runtime/characterization_tests.rs; `a_server_listens_on_server_ip_not_on_its_telemetry_host`, `a_proxy_listens_everywhere_unless_its_telemetry_host_says_otherwise` in src-tauri/src/app/support/ports.rs)

## BUG-041 [medium] [confirmed] A reassigned port is only checked against other managed servers, never against the OS
- Where: src-tauri/src/app/commands/runtime.rs:413 (find_next_available_port), start path port reassignment
- What happens: when mserve moves a server to the next free port, "free" means "not used by another mserve server". A port held by an unmanaged process (another Minecraft server, a game, a dev server) can be handed out, and the JVM then fails with "Address already in use".
- Trigger: something outside mserve listening on 25566, and two mserve servers both configured for 25565.
- How to confirm: Confirmed 2026-12-15: with a plain TCP listener bound to 25566 and a managed server on 25565, `resolve_start_port` for a second server on 25565 returned 25566.
- Suggested test: bind a TCP listener on the candidate port in the test, and assert the search skips it.
- Status: fixed in fix/bug-040-041 (tests: `a_reassigned_port_skips_ports_the_os_will_not_give_out`, `a_waking_server_can_be_moved_to_the_port_its_own_listener_holds` in src-tauri/src/app/commands/runtime/characterization_tests.rs; `a_port_held_by_another_process_cannot_be_bound` in src-tauri/src/app/support/ports.rs)

## BUG-042 [medium] [confirmed] The backend writes config files while the server runs; only the editor's lock prevents it
- Where: src-tauri/src/app/commands/config_files.rs:121 (write_managed_server_config_file)
- What happens: `write_managed_server_config_file` never checks the server's lifecycle state. The only protection against writing server.properties (or another managed file) under a running server is the frontend lock, which BUG-010 showed can be bypassed. A running server ignores or overwrites the change.
- Trigger: any caller of the command while the server is `online`, `starting` or `stopping`.
- How to confirm: Confirmed 2026-12-15: with the runtime entry `online`, `starting` and `stopping`, `write_managed_server_config_file_blocking` replaced server.properties and returned Ok each time. ops.json saved the same way while `online`.
- Suggested test: calling the write command for a directory with a running runtime entry returns an error and leaves the file unchanged. Mind the files that are meant to be editable while running (BUG-009).
- Status: fixed in fix/bug-042-043-071 (tests: config_files.rs `a_running_server_refuses_every_config_file_but_the_whitelist`, `saving_sends_nothing_when_the_server_is_down_or_the_file_is_not_the_whitelist`; server-config-files.test.ts "locks every other file, since the backend refuses to save it while the server runs (BUG-042)")

## BUG-043 [low] [confirmed] The config editor's Save can still write in the frame the server starts
- Where: src/components/server-config-file-editor/use-managed-config-file.ts:43 (`isLocked`), :75 (`save` reads `isLocked` from the last render)
- What happens: `save` closes over `isLocked` from the render it was created in. A Save click in the same frame the server starts, before the re-render locks the editor and dismisses the toast, still writes.
- Trigger: click Save at the moment the server starts (for example started from the tray or another window).
- How to confirm: Confirmed 2026-12-15: rendered `useManagedConfigFile`, kept its `save`, then locked the editor. The new `save` did nothing, but the kept one still called `write_managed_server_config_file`. The one-frame timing itself was not staged.
- Suggested test: read the lock from a ref, and assert a save issued after the lock flips but before re-render does not invoke the write command.
- Status: fixed in fix/bug-042-043-071 (the backend refuses that save since BUG-042, and the editor now shows the error as a toast and keeps the edit. Tests: use-managed-config-file.test.tsx "reports a save the backend refused because the server just started, and keeps the edit (BUG-043)")

## BUG-044 [low] [confirmed] A firewall setup that fails partway leaves the rules it already added
- Where: src-tauri/src/app/support/windows_firewall.rs:91 (forward_port_windows_firewall_elevated); src-tauri/src/app/commands/network.rs:121 (non-admin loop, `add_windows_firewall_rule(...)?`)
- What happens: since BUG-025 a failed rule makes the command return an error, but the rules added before it stay in Windows Firewall. mserve does not record them, so unless the user retries (which deletes and re-adds rules by name), those ports stay open in the firewall with nothing in mserve showing it.
- Trigger: a firewall setup where the third or fourth rule fails (policy restriction, or a security product blocking netsh).
- How to confirm: Confirmed 2026-12-15: ran the real command chain from `elevated_firewall_cmd_chain` with stand-in commands, the third add failing. It exited 1, the results of adds 1 and 2 stayed, and add 4 never ran. Nothing in the chain or in the admin loop in network.rs removes earlier rules. Not run with real `netsh` rules.
- Suggested test: with a stand-in that fails on the third add, the rules created so far are deleted before the error is returned.
- Status: fixed in fix/bug-044 (tests: windows_firewall::tests::elevated_script_removes_every_rule_when_an_add_fails, elevated_script_keeps_every_rule_when_all_adds_succeed, elevated_chain_still_fails_when_the_cleanup_fails_or_succeeds, elevated_chain_for_the_longest_port_fits_the_command_line_limit, admin_path_removes_every_rule_and_returns_the_original_error_when_an_add_fails, admin_path_returns_the_original_error_when_the_cleanup_fails, admin_path_keeps_every_rule_when_all_adds_succeed, admin_path_never_runs_a_program_from_the_current_directory)

## BUG-045 [low] [confirmed] Servers broken by a Java re-download before the BUG-015 fix are not repaired
- Where: src-tauri/src/app/commands/java_download.rs:265 (replace_install_dir), :303 (keep_runtime_folder_name)
- What happens: BUG-015 keeps pinned paths working for future re-downloads. A server whose pin already points at the old folder name (for example `temurin-21/jdk-21.0.5+11-jre/bin/java` when the folder is now `jdk-21.0.8+9-jre`) still fails to start, and nothing rewrites the pin.
- Trigger: a server pinned to a Temurin runtime that was re-downloaded with an older mserve build.
- How to confirm: Confirmed 2026-12-15: with only `temurin-21/jdk-21.0.8+9-jre` on disk and the pin at `jdk-21.0.5+11-jre`, `resolve_java_executable` returned the missing path. The frontend does the same: `resolveServerJavaExecutable` returns a pin without checking that it exists.
- Suggested test: a missing managed pin under `temurin-<major>/` that holds exactly one runtime resolves to that runtime (and the pin is rewritten), while an unmanaged missing pin still errors.
- Status: fixed in fix/imports-and-versions (#231). The pin is resolved on each start, not rewritten, so Settings still shows the old path (test: `a_pin_into_a_renamed_runtime_folder_finds_the_runtime`).

## BUG-046 [low] [confirmed] read_property doesn't parse server.properties the way Java does
- Where: src-tauri/src/app/support/server_properties.rs:183 (read_property)
- What happens: Java's `Properties` treats keys as case-sensitive, lets the last duplicate win, and supports line continuations. `read_property` matches keys case-insensitively, returns the first match, trims trailing whitespace and ignores continuations. A hand-edited file with two `level-name` or `server-port` lines, or a value with a trailing space, resolves differently in mserve than in the server. Since BUG-012, `level-name` decides where datapacks go.
- Trigger: a server.properties with two `server-port` lines.
- How to confirm: Confirmed 2026-12-15: compared `read_property` with a real `java.util.Properties`. Two `server-port` lines: mserve 25565, Java 25570. `Server-Port=1` read as `server-port`: mserve 1, Java null. `level-name=world ` (trailing space): mserve trims it, Java keeps it. `level-name=my\` continued by `world`: mserve `my\`, Java `myworld`. The repeated-key part is the same cause as BUG-070, so fix them together.
- Suggested test: a file with `server-port=25565` then `server-port=25570` reads `25570`; `Server-Port=1` is not read as `server-port`.
- Status: fixed in fix/bug-046-070, except that spaces around a value are deliberately ignored on read (tests: `keys_are_case_sensitive`, `whitespace_around_a_value_is_ignored_on_read`, `rcon_values_the_server_rejects_for_a_trailing_space_are_rewritten`, `a_continued_line_is_one_entry`, `escapes_in_keys_and_values_are_decoded`, `a_written_value_is_the_one_read_back` and `an_rcon_password_with_escapes_is_the_one_the_server_uses` in `server_properties.rs`, `telemetry_port_follows_the_effective_server_port` in `mserve_config.rs`)

## BUG-047 [low] [confirmed] Paper/Bukkit `world-container` is ignored, so datapacks and worlds are looked for in the wrong folder
- Where: src-tauri/src/app/support/items.rs:25 (level_directory); world scan in src-tauri/src/app/support/scan.rs
- What happens: Bukkit-based servers can keep worlds in a subfolder via `world-container` in bukkit.yml or the `--universe` / `-W` launch flag. mserve resolves `level-name` relative to the server root only, so datapacks are installed into a folder the server never loads, and worlds aren't listed.
- Trigger: a Paper server with `world-container: worlds` in bukkit.yml.
- How to confirm: Confirmed 2026-12-15: with `settings: world-container: worlds` in bukkit.yml, `level_directory` returned `<server>/world`. `world-container` and `--universe` appear nowhere in the backend. Not run against a real Paper server.
- Suggested test: with bukkit.yml setting `world-container: worlds` and `level-name=world`, `level_directory` returns `worlds/world`.
- Status: fixed in fix/bug-047 (tests: `worlds_and_datapacks_follow_world_container_in_bukkit_yml`, `world_container_in_bukkit_yml_counts_only_where_the_server_reads_it`, `a_world_container_in_paper_global_yml_replaces_bukkit_yml`, `the_world_container_launch_flag_wins`, `a_level_name_is_resolved_from_the_world_container` and `toggling_a_world_moves_it_out_of_and_back_into_the_container` in support/items.rs, `worlds_are_listed_from_the_world_container` and `worlds_a_backup_copies_are_marked` in support/scan.rs, `a_world_is_uploaded_into_the_world_container` in commands/items.rs, plus the BUG-047 tests in server-item-list.test.tsx and server-backups-tab.test.tsx). Backups still only cover worlds in the server root; the Backups tab names the ones they miss

## BUG-048 [medium] [confirmed] Crash recovery and externally started servers still see an empty Java list during the startup scan
- Where: src/pages/server/hooks/use-server-runtime.ts:101 (recoveryEnvRef holds `javaRuntimes` from the last render), :312 and :385 (boot-crash recovery and starts mserve didn't trigger read it)
- What happens: BUG-013 made Start wait for the startup Java scan (`waitForRuntimes`), but these two paths still read the runtime list as it was when the page rendered. A boot crash or a supervisor-driven start in the first seconds after launch sees no Java and can offer a download or fail recovery although Java is installed.
- Trigger: open a server page right after launching mserve while a server with auto-restart crashes on boot.
- How to confirm: Confirmed 2026-12-15: drove the server page hook and the app-wide monitor (src/components/server-runtime-monitor.tsx, which has the same flaw) through starting, `UnsupportedClassVersionError` and crashed with an empty Java list. Both called `ensureJava(21)`, the download offer, and never waited for the scan. With the list loaded, both restarted on an installed Java instead. A realistic trigger: "run in background" destroys the window, so reopening it repeats the scan while servers keep running.
- Suggested test: with detection pending, a boot-crash recovery that needs Java waits for `waitForRuntimes()` instead of reading the empty list.
- Status: fixed in fix/bug-048-064 (tests: `boot crash during the startup Java scan` in src/pages/server/hooks/use-server-runtime.test.tsx and src/components/server-runtime-monitor.test.tsx, `assumes the Java a caller would resolve when nobody recorded the start` and `does nothing more once cancelled while waiting for the Java scan` in src/lib/server-start-recovery.test.ts)

## BUG-049 [medium] [confirmed] The create-server wizard can run a loader or modpack installer with no Java during the startup scan
- Where: src/pages/create-server/CreateServerContext.tsx:187 (`runtimes` from useJavaRuntimes), :425 (modpack Forge/NeoForge installer picks the newest runtime from the list), :508 (Forge installer path)
- What happens: the wizard reads the Java list directly instead of waiting for detection. Submitting during the startup scan passes an empty list, so the Forge/NeoForge or modpack installer runs with no Java (or the wrong one) and fails.
- Trigger: launch mserve and create a Forge or modpack server within the first seconds.
- How to confirm: Confirmed 2026-12-15: rendered `CreateServerProvider` with detection pending and submitted a Forge server. `install_loader_server` was called with no `javaExecutable`, and `waitForRuntimes` was never called. The modpack path reads the same list (by reading, not run). A set global default Java hides the Forge case.
- Suggested test: with detection pending, submitting a Forge server waits for `waitForRuntimes()` before invoking the installer.
- Status: fixed in fix/bug-049-050 (tests: CreateServerContext.test.tsx "waits for the Java scan before installing ... (BUG-049)", for a Forge server and a modpack)

## BUG-050 [low] [confirmed] An older Java scan can overwrite a newer rescan, and a failed startup scan is never retried
- Where: src/data/java-runtimes.tsx:39 (rescan), :62 (waitForRuntimes)
- What happens: `rescan` never cancels or ignores an older detection, so a slow startup scan that finishes after a newer rescan overwrites `runtimes` with stale results. If the startup scan fails, `waitForRuntimes` keeps returning `[]` until the user rescans by hand. Starts that wait on it also show no feedback while waiting (only `isBusy` is set).
- Trigger: click Rescan in the Java settings while the startup scan is still running on a slow machine.
- How to confirm: Confirmed 2026-12-15: scratch Vitest tests. A startup scan that resolved after a newer rescan replaced its result. After a failed startup scan, `waitForRuntimes` returned `[]` without calling detection again.
- Suggested test: start detection A, then B; resolve B, then A; assert `runtimes` holds B's result.
- Status: fixed in fix/bug-049-050 (tests: java-runtimes.test.tsx "overlapping Java scans (BUG-050)" and "waitForRuntimes after a failed scan (BUG-050)")

## BUG-051 [low] [confirmed] Force Kill on a server that already exited skips its on-close backup
- Where: src-tauri/src/app/commands/runtime.rs:1324 (force_kill_server_blocking sets `force_killed = true` at :1356 without checking the child)
- What happens: if the JVM has already exited on its own but the supervisor hasn't polled yet, Force Kill still marks the runtime `force_killed`. The supervisor then skips the on-close backup of a world that saved cleanly.
- Trigger: the server stops by itself (console `stop`), and Force Kill is clicked within the poll interval.
- How to confirm: Confirmed 2026-12-15: ran `force_kill_server_blocking` against a headless Tauri app with a child that had already exited with code 0. It set `force_killed = true`, which makes `backs_up_on_close` skip the on-close backup.
- Suggested test: when `child.try_wait()` returns `Some`, force kill leaves `force_killed` false.
- Status: fixed in fix/bug-051-052 (tests: force_kill_leaves_an_already_exited_child_to_its_supervisor, force_kill_ends_a_running_child_and_marks_the_runtime)

## BUG-052 [low] [confirmed] Clicking Stop repeatedly keeps restarting the force-kill grace period
- Where: src-tauri/src/app/commands/runtime.rs:1093 (mark_stopping sets `stop_requested_at = Some(Instant::now())` at :1096 on every call)
- What happens: each Stop click, restart or console `stop` resets the ~10s grace period, so a hung server is never force-killed while someone keeps clicking Stop.
- Trigger: a server that hangs on shutdown, and Stop clicked every few seconds.
- How to confirm: Confirmed 2026-12-15: a second `mark_stopping` 50 ms after the first moved `stop_requested_at` by 50 ms, and the supervisor measures the grace period from that value. **The trigger above is not reachable from the UI, though:** once a server is stopping, Stop and Restart are hidden (`canStopStatus`, `canRestartStatus`) and console input is blocked (`closing`). Only a direct IPC call, or a click before the first state event arrives, resets it. Treat this as a hardening item.
- Suggested test: calling `mark_stopping` twice keeps the first `stop_requested_at`.
- Status: fixed in fix/bug-051-052 (tests: a_repeated_stop_request_keeps_the_first_grace_period)

## BUG-053 [low] [confirmed] Imported Velocity servers are never offered an update
- Where: src/lib/server-update-service.ts:52 (Velocity expects `<family>-<build>` such as `3.3.0-SNAPSHOT-451`); src-tauri/src/app/support/mserve_config.rs (default_provider_for_file stores `3.4.0` on import)
- What happens: import stores `3.4.0` from `velocity-3.4.0-SNAPSHOT-500.jar`, but the version list uses `3.4.0-SNAPSHOT` as the family. The families never match, so the check always reports "Up to date."
- Trigger: import a Velocity server and run the update check after a newer build is out.
- How to confirm: Confirmed 2026-12-15: scratch Vitest test. With `provider_version: '3.4.0'` (what `infer_version_from_jar_file` takes from `velocity-3.4.0-SNAPSHOT-500.jar`) and build 520 of `3.4.0-SNAPSHOT` as the latest, `checkServerJarUpdate` returned `up-to-date`. A newer version family (3.5.0) would still be offered.
- Suggested test: an imported Velocity server with `provider_version: '3.4.0'` and a newer `3.4.0-SNAPSHOT` build available is not reported as up to date.
- Status: fixed in fix/bug-053-054-055 (tests: "a_velocity_jar_keeps_its_snapshot_and_build" and "an_already_imported_velocity_server_gets_its_build_back" in src-tauri/src/app/support/mserve_config.rs; "can't compare an import whose snapshot and build were lost", "offers a newer build of the snapshot an import runs" and "offers the release to a server on its snapshot, and never another snapshot" in src/lib/server-update-service.test.ts)

## BUG-054 [low] [confirmed] A server is reported "Up to date" when the latest build can't be looked up
- Where: src/lib/server-update-service.ts:197–209 (same-family branch), :228 (`latest.build == null` returns false)
- What happens: if the provider API returns no build number for the newest release, a server on that same Minecraft version is reported as up to date instead of "can't compare".
- Trigger: the provider API returns a version with no builds (for example right after a new Minecraft release).
- How to confirm: Confirmed 2026-12-15: scratch Vitest test, but **with a different trigger than the one above.** A version with no builds makes `resolve_provider_version` fail, which shows as an error, not "Up to date". The case that does happen is Fabric: its `provider_version` is the loader version (`0.16.10`), which is never a build number. A Fabric server on loader 0.15.0 with 0.16.10 available, on the same Minecraft version, returned `up-to-date`, so loader updates are never offered.
- Suggested test: a same-family check where the latest build is null returns an "unknown" status, not `up-to-date`.
- Status: fixed in fix/bug-053-054-055 (tests: "can't compare a different loader version", "is up to date on exactly the latest loader version" and "can't compare when the latest build is unknown" in src/lib/server-update-service.test.ts)

## BUG-055 [low] [confirmed] The jar update section shows "Checking" as the current version when a check can't compare
- Where: src/components/server-jar-update-section.tsx:194 (`currentLabel ?? 'Checking'`)
- What happens: when the update check returns an "unknown" or "can't compare" result without a `currentLabel`, the current-version field reads "Checking" forever.
- Trigger: an imported server whose build is unknown (see BUG-019's fix), then open its update section.
- How to confirm: Confirmed 2026-12-15: rendered `ServerJarUpdateSection` with a finished "unsupported" result, a failed check and an idle entry. All three showed "Checking" as the current version.
- Suggested test: render the section with an unknown-status entry and assert the current version shows the stored version or a dash, not "Checking".
- Status: fixed in fix/bug-053-054-055 (tests: "shows the stored version after ...", "shows a dash when no version is stored" and "shows 'Checking' only while a check is running" in src/components/server-jar-update-section.test.tsx)

## BUG-056 [medium] [confirmed] A normal sync adopts the id from mserve.json, orphaning network membership
- Where: src/data/servers.tsx:458 (the `changed` check compares `server.id !== config.id`), :488 (`mapSyncedConfigToServer(config)` overwrites the id); src/pages/server/server-settings-panel.tsx (~433, same merge after a settings save)
- What happens: when the `id` in a server's mserve.json differs from mserve's own id for it, a routine sync replaces the stored id with the file's. Networks still reference the old id, so the server drops out of its network, the same outcome BUG-016 fixed for the repair path.
- Trigger: copy a server folder (or restore an old mserve.json) so the file's id differs, then open the server page.
- How to confirm: Confirmed 2026-12-15: rendered `ServersProvider` with stored id `stored-id` and a synced mserve.json holding `file-id`. The store switched to `file-id`. The settings-panel merge was not run.
- Suggested test: syncing a config whose id differs keeps the stored id and the network membership.
- Status: fixed in fix/bug-056 (tests: "keeps the stored ids when mserve.json files hold other ones, while applying their settings" and "changes nothing when only the id in mserve.json differs" in src/data/servers-disk-sync.test.tsx, "is left out of the update for a server mserve already knows" in src/lib/mserve-server-mapper.test.ts, `sync_writes_the_supplied_id_over_a_different_one_only_once` in src-tauri/src/app/commands/setup.rs)

## BUG-057 [medium] [likely] Replacing a world trashes the old world before the swap, so a failed swap leaves no world
- Where: src-tauri/src/app/commands/items.rs:138–149 (`trash::delete(&destination)` runs before `fs::rename(&staging, &destination)`)
- What happens: the old world is moved to the trash first. If the rename then fails (file lock from an antivirus or indexer, cross-volume edge cases), the staging copy is removed and the server has no world, with only the raw OS error shown. If mserve is closed or crashes mid-upload, a hidden `.<name>.mserve-upload` folder is left in the server directory and never cleaned up.
- Trigger: upload a replacement world while something holds a handle inside the staging folder, or quit mid-upload.
- How to confirm: not run. Found while fixing BUG-017.
- Suggested test: when the rename fails, the original world is still in place (rename the old world aside first and roll back on failure), and a stale `.mserve-upload` folder is removed on the next upload or scan.
- Status: fixed in fix/bug-017 (PR #90): uploads now move the old items aside and roll back on failure (`a_failed_install_puts_every_replaced_item_back`)

## BUG-058 [low] [confirmed] All servers share one storage-limit toast, so one server's failure replaces another's
- Where: src/components/server-runtime-monitor.tsx:311, src/pages/server/hooks/use-server-backup-actions.ts:83 and :246, src/pages/server/server-backups-tab.tsx:328 (all use the fixed id `backup-storage-limit`)
- What happens: the toast id is not per server, so when two servers hit their storage limit, the second toast replaces the first and the first server's problem disappears from view.
- Trigger: two servers over their storage limit whose automatic backups fail close together.
- How to confirm: Confirmed 2026-12-15: sent storage-limit failures for two servers through the app-wide monitor with a real sonner `Toaster`. The second toast replaced the first. Other backup failures use a per-server id, and both stayed. Two places use the shared id: server-runtime-monitor.tsx and use-server-backup-actions.ts (manual backup). The restore toast now has its own id (`restore-storage-limit`), also shared between servers. The id in server-backups-tab.tsx is a form field, not a toast.
- Suggested test: storage-limit toasts for two different servers use different ids.
- Status: fixed in fix/bug-058 (tests: `shows one storage limit toast per server, under the id manual backups use (BUG-058)` in src/components/server-runtime-monitor.test.tsx; `keeps the storage limit toasts of two servers apart (BUG-058)` in src/pages/server/hooks/use-server-backup-actions.test.tsx)

## BUG-059 [medium] [confirmed] A proxy's real port is never read from velocity.toml or config.yml
- Where: src-tauri/src/app/support/mserve_config.rs:330 (detect_default_telemetry_port reads only `server-port` from server.properties, falling back to 25565)
- What happens: proxies keep their bind address in `velocity.toml` (`bind`) or BungeeCord's `config.yml` (`host`). mserve never reads either, so a proxy's port is assumed to be 25565. BungeeCord's default of 25577 is treated as 25565, which breaks telemetry, port conflict checks and status probing for that proxy.
- Trigger: import or create a BungeeCord or Velocity proxy listening on a port other than 25565.
- How to confirm: Confirmed 2026-12-15: `detect_default_telemetry_port` returned 25565 for a directory with `bind = "0.0.0.0:25577"` in velocity.toml, and for one with `host: 0.0.0.0:25577` in config.yml.
- Suggested test: a directory with `velocity.toml` `bind = "0.0.0.0:25577"` (and a BungeeCord `config.yml` with `host: 0.0.0.0:25577`) detects port 25577.
- Status: fixed in fix/bug-059 (tests: `velocity_bind_is_read`, `bungeecord_listener_host_is_read`, `a_missing_config_file_has_no_bind` in src-tauri/src/app/support/proxy_config.rs; `a_proxy_port_comes_from_its_own_config_file`, `a_proxy_without_a_bind_uses_its_own_default_port` in src-tauri/src/app/support/mserve_config.rs; `a_proxy_listens_on_the_address_in_its_own_config_file` in src-tauri/src/app/support/ports.rs; `a_proxys_default_target_follows_its_own_bind` in src-tauri/src/app/support/telemetry.rs)

## BUG-060 [low] [confirmed] The telemetry test probe_is_false_for_a_closed_port is flaky
- Where: src-tauri/src/app/support/telemetry.rs:684
- What happens: the test binds an ephemeral port, drops the listener, then asserts nothing is listening. Another test running in parallel (the fake servers also bind port 0) can be handed the same port in between, so the probe succeeds and the test fails. This is the likely cause of an unexplained pre-push failure seen while fixing earlier bugs.
- Trigger: `cargo test` with many tests running in parallel.
- How to confirm: Confirmed 2026-12-15: repeated the test's bind, drop, probe steps while eight threads opened and closed listeners on port 0. The probe hit a listener in 4 of 1500 and 5 of 1500 runs. With no other listeners it was 0 of 3000. The earlier pre-push failure itself was not traced to this test.
- Suggested test: probe a port that is reserved but not listening (for example a bound socket that never calls listen), or retry with a fresh port before failing.
- Status: fixed in fix/bug-060 (tests: `probe_is_false_for_a_closed_port`, `slp_against_dead_port_is_offline_default` in src-tauri/src/app/support/telemetry.rs)

## BUG-061 [medium] [confirmed] Some Velocity defaults shown in the velocity.toml editor are wrong
- Where: src/lib/server-config-files.ts:177 (VELOCITY_FEATURED_PROPERTIES: `bind` default `0.0.0.0:25577` at :214, `log-player-connections` default `false` at :196, the motd default)
- What happens: `bind` defaults to `0.0.0.0:25577`, which is BungeeCord's port, while Velocity's own default is `0.0.0.0:25565`. `log-player-connections` is shown as off, though Velocity defaults it to on, and the motd default lacks Velocity's colour (`<#09add3>`). Before BUG-032's fix, saving any edit to a velocity.toml without `bind` silently moved the proxy to port 25577. Since that fix, a missing key keeps Velocity's real default, but the editor still shows the wrong value for it.
- Trigger: open a velocity.toml that lacks `bind` or `log-player-connections` in the editor.
- How to confirm: Confirmed 2026-12-15: checked against Velocity's own default-velocity.toml (config-version 2.8, dev/3.0.0 branch): `bind = "0.0.0.0:25565"`, `log-player-connections = true`, `motd = "<#09add3>A Velocity Server"`. The editor shows `0.0.0.0:25577` and off.
  **Worse than described:** `log-player-connections` and `log-command-executions` live under `[advanced]` in that file, but the editor reads and writes them at the top level. On the stock file, `log-player-connections = true` shows as off, and turning on `log-command-executions` adds a top-level key and leaves `[advanced]` at `false`, so neither checkbox does anything.
- Suggested test: the Velocity featured definitions' defaults match Velocity's generated velocity.toml.
- Status: fixed in fix/bug-061 (tests: "shows Velocity's own generated defaults for missing keys (BUG-061)", "reads and writes the logging settings in [advanced] (BUG-061)", "keeps the logging settings out of the advanced table field, so neither overwrites the other (BUG-061)", "ignores a stray top-level logging key, as Velocity does (BUG-061)" in src/components/server-config-file-editor/config-editors.test.ts)

## BUG-062 [low] [confirmed] Clearing a number field in velocity.toml saves 0
- Where: src/components/server-config-file-editor/toml-config.ts (number branch of the featured-property save), src/components/server-config-file-editor/utils.ts (parsePropertyNumber turns `''` into `0`)
- What happens: the Velocity version of BUG-033. Clearing a number field whose key is in the file (for example `show-max-players = 500`) saves `show-max-players = 0` with no error.
- Trigger: clear a featured number field in the velocity.toml editor and save.
- How to confirm: Confirmed 2026-12-15: scratch Vitest test. Clearing `show-max-players = 500` and building the file gave `show-max-players = 0` with no error.
- Suggested test: clearing a present number key either keeps the old value or refuses the save with a message; it is never written as `0`.
- Status: fixed in fix/bug-033-062 (tests: "refuses to save a cleared number that had a value (BUG-062)", "keeps a featured value that was already blank in the file (BUG-062)" in src/components/server-config-file-editor/config-editors.test.ts)

## BUG-063 [low] [confirmed] Fabric modpack server jars are downloaded without a checksum
- Where: src-tauri/src/app/commands/modpack.rs:190 (install_fabric_loader passes `None` to download_to_file)
- What happens: the Fabric server launcher jar for a modpack is downloaded unverified. src-tauri/CLAUDE.md asks for the provider's published hash whenever there is one.
- Trigger: install any Fabric modpack.
- How to confirm: Checked 2026-12-15: the jar is downloaded unverified, but Fabric publishes nothing to verify it against. The meta API generates the jar on request; its API index lists no checksum route, the loader and installer listings showed no hash for it, and the jar response has no hash header.
- Suggested test: if a hash is published, the Fabric server jar download passes it as a `Checksum`.
- Status: closed (won't fix, 2026-12-15): there is no published hash to check.

## BUG-064 [low] [confirmed] nogui boot recovery silently does nothing when no Java executable resolves
- Where: src/lib/server-start-recovery.ts:145–174 (the nogui step marks itself attempted and clears its error flag before checking `executablePath`)
- What happens: if no Java executable resolves, the nogui step is used up and its error flag cleared, but no retry happens and nothing is reported. The server stays crashed with no explanation of the nogui problem.
- Trigger: a nogui "unrecognized option" boot failure on a server whose Java path no longer resolves.
- How to confirm: Confirmed 2026-12-15: scratch Vitest test. With the nogui error flagged, no recorded executable and no Java runtimes, `recoverFromBootCrash` returned `none`, reported nothing, and marked the bare-`nogui` step as used. The user still sees the normal crash, just not the cause. This needs a start mserve didn't record, such as a wake or auto-restart, so the empty list in BUG-048 is the likely way in.
- Suggested test: a nogui failure with no resolvable Java reports a message (or leaves the step available) instead of returning silently.
- Status: fixed in fix/bug-048-064 (tests: `explains why it cannot retry without nogui when no Java resolves, and keeps the step` in src/lib/server-start-recovery.test.ts)

## BUG-065 [medium] [confirmed] A backup can be deleted while it is being restored from or written to
- Where: src-tauri/src/app/commands/backups.rs:137 (delete_server_backup takes no restore claim and doesn't check for a running automatic backup)
- What happens: deleting a backup in the middle of a restore from it, or while an automatic backup is still writing it, trashes the folder under the running operation. The restore can then fail halfway or bring back a partial world.
- Trigger: start a restore (or let an automatic backup start), then delete that backup from the list before it finishes.
- How to confirm: Confirmed 2026-12-15: with an active restore claim on the server, `delete_server_backup` returned Ok and the backup was gone. It doesn't check `is_auto_backup_running` either (by reading). In the UI, Delete is disabled during a restore and while the server is online, so the reachable case is the on-close backup, which runs after the server has stopped.
- Suggested test: delete_server_backup on a backup with an active restore claim (or an in-progress automatic backup) returns an error and leaves the folder in place.
- Status: fixed in fix/bug-065-066-067 (tests: `delete_is_refused_while_a_restore_runs`, `delete_is_refused_while_an_automatic_backup_runs`, `a_restore_is_refused_while_a_delete_works` in src-tauri/src/app/commands/backups.rs)

## BUG-066 [low] [confirmed] A symlink or junction inside .backups passes the backup path guard and acts on its target
- Where: src-tauri/src/app/commands/backups.rs:16 (resolve_backup_inside_root canonicalizes before checking)
- What happens: a link inside `.backups` that points at another backup canonicalizes to that backup, so it passes the guard. Delete or lock then acts on the target, which may be a locked backup, instead of the link.
- Trigger: a symlink or junction created by hand inside `.backups`.
- How to confirm: Confirmed 2026-12-15: made a junction in `.backups` pointing at another backup. `resolve_backup_inside_root` returned the target, and locking through the link wrote the target's `.mserve-backup.json`. Delete passes through the same guard but was not run on the link.
- Suggested test: delete or lock on a link inside `.backups` either refuses or acts on the link only, never on its target.
- Status: fixed in fix/bug-065-066-067 (tests: `lock_refuses_a_link_and_leaves_its_target_alone`, `delete_refuses_a_link_and_leaves_its_target_alone` in src-tauri/src/app/commands/backups.rs)

## BUG-067 [low] [confirmed] Deleting or locking a backup skips the proxy check that create and restore have
- Where: src-tauri/src/app/commands/backups.rs:137 (delete_server_backup) and :156 (set_server_backup_locked); create and restore call `ensure_not_proxy` at :46 and :116
- What happens: proxies have no backups in the UI, but these two commands accept a proxy's directory over IPC, unlike create and restore.
- Trigger: an IPC call to either command with a proxy server's directory.
- How to confirm: Confirmed 2026-12-15: in a Velocity server's directory, where `ensure_not_proxy` refuses, both `set_server_backup_locked` and `delete_server_backup` returned Ok.
- Suggested test: both commands return the proxy error for a proxy directory.
- Status: fixed in fix/bug-065-066-067 (tests: `lock_refuses_a_proxy`, `delete_refuses_a_proxy` in src-tauri/src/app/commands/backups.rs)

## BUG-068 [low] [confirmed] A failed loader install can hide the real error behind stderr warnings
- Where: src-tauri/src/app/commands/loader_install.rs:88 (the error shows the last 5 lines of stdout followed by all of stderr)
- What happens: when the Forge or NeoForge installer fails, the message joins stdout's tail and stderr. Many stderr warnings can push the real error, which the installer prints last on stdout, out of view.
- Trigger: an installer run that prints many warnings to stderr and then fails.
- How to confirm: Confirmed 2026-12-15: an installer stand-in that printed its error on stdout and six warnings on stderr gave a message holding only the last five warnings. The code keeps the last 5 lines of stdout followed by stderr, so five stderr lines are enough to hide the cause.
- Suggested test: with noisy stderr and a final stdout error line, the reported message includes that stdout line.
- Status: fixed in fix/jvm-options (#228) (test: `stderr_warnings_do_not_hide_the_installers_error`).

## BUG-069 [low] [not a bug] Saving server settings can drop a runtime entry whose exited child isn't reaped yet
- Where: src-tauri/src/app/commands/settings.rs:140 (liveness check `try_wait() == Ok(None)`, the same pattern BUG-021 fixed in the start path)
- What happens: a child that exited but wasn't reaped by its supervisor looks gone, so update_server_settings can remove its entry. The supervisor then skips its terminal handling (event, on-close backup, `release_child_from_app_lifetime` on Linux). Mostly masked, because the state stays Online/Stopping until the supervisor reaps.
- Trigger: save settings in the moment between a server's exit and its supervisor's next poll.
- How to confirm: Does not happen, checked 2026-12-15. Ran `update_server_settings` against a headless Tauri app with an exited, unreaped child in each state a child can have (`starting`, `online`, `stopping`). Every save was refused with "Server must be offline before editing settings." and the entry kept its child.
- Suggested test: with an exited but unreaped child, saving settings leaves the entry in place.
- Status: closed (not a bug, 2026-12-15). The supervisor clears the child and sets the final state under one lock, so an unreaped child always has a state the settings save refuses.

## BUG-070 [medium] [confirmed] mserve reads the first value of a repeated server.properties key, but Minecraft uses the last
- Where: src-tauri/src/app/support/server_properties.rs:183 (read_property returns the first non-empty value); used by ensure_rcon_enabled, read_rcon_config and the rcon.port / rcon.password reads
- What happens: with `enable-rcon=true` followed later by `enable-rcon=false`, mserve sees RCON as on and skips its write, but the server reads `false` and starts with RCON off, so the console and live stats don't work. The same applies to the RCON port and password.
- Trigger: a server.properties with a key repeated (hand-edited, or merged by a tool).
- How to confirm: Confirmed 2026-12-15: with `enable-rcon=true` followed later by `enable-rcon=false`, `ensure_rcon_enabled` left the file unchanged, and a real `java.util.Properties` reads `false`. With `rcon.port` repeated (40000, then 40005), mserve used 40000. `last_property_value` in the same file already does it the right way.
- Suggested test: read_property on a file with a repeated key returns the last value.
- Status: fixed in fix/bug-046-070 (tests: `the_last_value_of_a_repeated_key_wins` and `a_later_enable_rcon_false_is_fixed_on_start` in `server_properties.rs`)

## BUG-071 [low] [confirmed] An editor opened before a start can write back the old RCON port and password
- Where: src-tauri/src/app/commands/config_files.rs (whole-file save of server.properties); src-tauri/src/app/support/server_properties.rs (ensure_rcon_enabled sets rcon.port / rcon.password on start)
- What happens: if the server.properties editor loaded the file before a start provisioned RCON, saving it afterwards writes the old (or missing) port and password back. mserve's stored RCON settings then no longer match the file until the next start.
- Trigger: open the server.properties editor, start the server, then save the editor.
- How to confirm: Confirmed 2026-12-15: the save half. With RCON provisioned on disk, saving text loaded earlier (`motd` only) dropped `rcon.port` and `rcon.password`, and text holding older values wrote those back. `keep_managed_properties` only protects `enable-rcon` and `broadcast-rcon-to-ops`. The impact is small: the editor is locked while the server runs, and the next start provisions missing values again. It only matters if the save gets past the lock (BUG-042, BUG-043).
- Suggested test: a whole-file save keeps the on-disk rcon.port / rcon.password when the edited text still has the values it loaded.
- Status: fixed in fix/bug-042-043-071 (tests: config_files.rs `a_save_keeps_the_rcon_port_and_password_set_since_the_editor_loaded`, `a_save_writes_an_rcon_port_or_password_the_user_edited`; use-managed-config-file.test.tsx "sends the text the editor loaded, so the backend can tell an edit from an old value (BUG-071)")

## BUG-072 [medium] [likely] A manual backup can be deleted while it is being written, or overlap a restore or start
- Where: src-tauri/src/app/commands/backups.rs:67 (create_server_backup takes neither the server's backup slot nor a restore claim)
- What happens: automatic backups, restores and deletes hold a claim that keeps them apart (BUG-065), but a manual backup holds none. Nothing in the backend stops a delete, a restore, an automatic backup or a server start while a manual backup is copying, so the backup can end up partial or be trashed half-written.
- Trigger: start a manual backup of a large world, then delete it, restore another backup or start the server before it finishes.
- How to confirm: not run. Found by reading while fixing BUG-065. Check which of these the UI already blocks while it is busy.
- Suggested test: with a manual backup in progress, delete_server_backup returns the "backup slot taken" error and leaves the folder in place.
- Status: fixed in fix/backup-data-loss (#204). A manual backup claims the server's backup slot, like deletes and automatic backups.

## BUG-073 [medium] [likely] Saving backup settings during a restore can delete the backup being restored
- Where: src-tauri/src/app/commands/backups.rs:91 (apply_server_backup_retention takes no claim and protects no backup); called after a settings save in src/pages/server/hooks/use-server-backup-actions.ts:179
- What happens: saving backup settings applies retention right away. If a restore is running, the backup it reads from is not protected, so a lower limit can delete it halfway through and leave a partial world.
- Trigger: start a restore of an old backup, then save a lower backup count or age limit before it finishes.
- How to confirm: not run. Found by reading while fixing BUG-065.
- Suggested test: apply_server_backup_retention during an active restore claim deletes nothing and returns an error.
- Status: fixed in fix/backup-data-loss (#204). Applying retention after a settings save takes the same claim.

## BUG-074 [low] [likely] A server whose port is held by another program can briefly show as online
- Where: src-tauri/src/app/support/supervisor.rs:327 (next_state turns `starting` into `online` as soon as anything accepts on the port)
- What happens: if another program already listens on the server's own port, mserve takes that program's answer as the server being up. The JVM then fails to bind and exits, so the server goes from online to crashed, and auto-restart can treat a boot that never worked as a crash worth retrying.
- Trigger: a program that accepts connections on the server's configured port but doesn't answer the status check, then Start.
- How to confirm: not run. Found by reading while fixing BUG-041.
- Suggested test: with a foreign listener on the server's port, a start never reports `online`.
- Status: fixed in fix/runtime-status (#232). Not covered: a program that takes the port between the check and Java's bind (tests: `a_start_notes_who_holds_the_servers_own_port`, `only_a_new_listener_on_a_held_port_is_the_server`).

## BUG-075 [low] [likely] A UTF-8 BOM hides the first server.properties key from the server, but not from mserve
- Where: src-tauri/src/app/support/server_properties.rs:168 (the BOM is stripped before the first line is parsed)
- What happens: Java doesn't skip a UTF-8 byte order mark, so it reads the first key with the mark attached and the server doesn't see that setting. mserve strips the mark, so it shows and uses a value the server ignores.
- Trigger: a server.properties saved as "UTF-8 with BOM" (for example by an older Notepad) whose first line is `server-port=25570`.
- How to confirm: partly checked while fixing BUG-046: a real `java.util.Properties` returned null for the first key of such a file. The test `a_utf8_bom_is_kept_and_the_first_key_still_matches` encodes mserve's current behaviour.
- Suggested test: after mserve sets a key that is on the first line of a file with a BOM, Java's parsing rules find that key.
- Status: fixed in fix/server-properties-edits (#230). mserve drops the mark on every start and save (tests: `a_start_drops_a_bom_and_keeps_every_other_byte`, `a_save_drops_a_utf8_bom`).

## BUG-076 [low] [likely] The server.properties editor drops trailing spaces from values on save
- Where: src/components/server-config-file-editor/properties-config.ts:66 (parsePropertiesMap trims each value)
- What happens: Java keeps trailing spaces in a value, but the editor trims them on load, so it doesn't show them and a save can remove them from settings the user didn't touch.
- Trigger: a value with a deliberate trailing space (for example in `motd`), then save any other edit.
- How to confirm: not run. Found by reading while fixing BUG-046. Check whether an untouched line is rewritten at all. Reading `server-port=25570 ` as 25570 is intended and should stay.
- Suggested test: saving an unrelated edit leaves a line with a trailing space byte-for-byte unchanged.
- Status: fixed in fix/server-properties-edits (#230) (test: "keep their trailing spaces when another one is saved (BUG-076)").

## BUG-077 [low] [likely] A stray space after `server-port` makes mserve and Minecraft use different ports
- Where: src-tauri/src/app/support/server_properties.rs (read_property ignores spaces around a value; ensure_rcon_enabled already rewrites padded RCON keys on start)
- What happens: mserve reads `server-port=25570 ` as 25570 on purpose, but Minecraft doesn't trim it and falls back to 25565. mserve then checks a port the server isn't on, so the server probably stays in `starting`.
- Trigger: a server.properties with a space after the port, then Start.
- How to confirm: not run as a whole. Found while fixing BUG-046.
- Suggested test: starting with `server-port=25570 ` rewrites the line as `server-port=25570` and leaves every other line unchanged.
- Status: fixed in fix/server-properties-edits (#230) (test: `a_start_removes_spaces_after_the_port_and_nothing_else`).

## BUG-078 [low] [likely] Clearing an op's level in the ops.json editor saves 0
- Where: src/components/server-config-file-editor/json-config.ts (parseJsonCellValue)
- What happens: the JSON version of BUG-062. `Number('')` is 0, so a cleared number cell is saved as 0 with no error.
- Trigger: clear the level of an entry in the ops.json editor and save.
- How to confirm: not run. Found by reading while fixing BUG-062.
- Suggested test: saving a cleared number cell that had a value is refused with a message naming it.
- Status: fixed in fix/config-editor-validation (#224) (test: "refuses to save a cleared op level instead of writing 0 (BUG-078)").

## BUG-079 [low] [likely] A blocked config save is easy to miss
- Where: src/components/server-config-file-editor/ (validation errors show only at the bottom of the editor)
- What happens: when a save is refused because a field is invalid, the message appears below the form. On a long form with the field further up, nothing visible happens after clicking Save.
- Trigger: clear `server-port` near the top of a long server.properties form and click Save.
- How to confirm: not run. Found by reading while fixing BUG-033. BUG-043's fix adds a toast for failed saves, so check what is left.
- Suggested test: a save refused by validation shows a message that doesn't depend on the scroll position.
- Status: fixed in fix/config-editor-validation (#224). The reason sticks to the bottom of the view in all four editors. Not checked in a real window (test: the "refused saves (BUG-079)" case).

## BUG-080 [low] [likely] Velocity's `bind` can be cleared and saved as an empty address
- Where: src/components/server-config-file-editor/toml-config.ts; VELOCITY_FEATURED_PROPERTIES in src/lib/server-config-files.ts
- What happens: `bind` is a text field without validation, so clearing it saves `bind = ""`. Velocity probably refuses to start with that.
- Trigger: clear the Bind field in the velocity.toml editor and save.
- How to confirm: not run. Found by reading while fixing BUG-062. Check what Velocity does with an empty `bind`.
- Suggested test: saving a cleared `bind` that had a value is refused with a message naming it.
- Status: fixed in fix/config-editor-validation (#224) (test: "refuses to save a cleared bind (BUG-080)").

## BUG-081 [low] [likely] Importing a copied server folder says "has been imported" but adds nothing
- Where: src/data/servers.tsx (addServer ignores a server whose id is already listed); src/components/import-server.tsx (checks only for a duplicate directory)
- What happens: a copied folder carries the original's id in its mserve.json. While the original is still listed, the import is dropped but reported as a success.
- Trigger: copy a server's folder, then import the copy.
- How to confirm: not run. Found by reading while fixing BUG-056.
- Suggested test: importing a folder whose id is already in use adds it under a new id.
- Status: fixed in fix/imports-and-versions (#231). A copy gets its own id, RCON credentials and no tunnel. A moved folder updates the listed server (tests: `importing_a_copied_folder_gives_it_its_own_identity`, `importing_a_moved_or_removed_server_keeps_its_id`).

## BUG-082 [medium] [likely] Saving a new BungeeCord proxy's settings can reset its port to 25565
- Where: src/lib/mserve-server-mapper.ts (buildCreatedServer hardcodes 25565)
- What happens: the backend saves a new BungeeCord or Waterfall proxy with its real default, 25577, but the frontend's copy says 25565 until the next sync. Saving the proxy's settings before then writes 25565 back.
- Trigger: create a BungeeCord proxy, then save its settings before its first start or an app restart.
- How to confirm: not run. Found by reading while fixing BUG-059.
- Suggested test: a newly created server takes its port from the backend's result.
- Status: fixed in fix/launch-runtime-bugs (#207). `initialize_server` returns the port it saved and the app uses it.

## BUG-083 [medium] [likely] Changing a network's base port doesn't update the port mserve checks for its proxy
- Where: src/lib/network-schema.ts (getProxyBind) and the network plan that writes velocity.toml
- What happens: a new base port rewrites Velocity's `bind`, but nothing seems to update the proxy's saved telemetry port. mserve then checks the old port, so status and conflict checks are wrong for that proxy.
- Trigger: change the base port of a network with a Velocity proxy, apply it and start the proxy.
- How to confirm: not run. Found by reading while fixing BUG-059.
- Suggested test: applying a network with a changed base port updates the proxy's telemetry port, and the members' ports if they have the same gap.
- Status: fixed in feat/proxy-network-manager (#208). Changing the public port moves the port mserve checks.

## BUG-084 [low] [likely] A proxy on an older Velocity version may be saved with the wrong default port
- Where: src-tauri/src/app/support/proxy_config.rs (default port per proxy type)
- What happens: before velocity.toml exists, mserve assumes 25565. Older Velocity versions may generate `bind = "0.0.0.0:25577"`, so the saved port would be wrong after the first start.
- Trigger: create a proxy with an older Velocity version and start it.
- How to confirm: the bug itself was not run. The older default is real: Velocity generated 25577, and used it when `bind` was missing, until its commit 00ed228 (2024-08-10, during 3.3.0-SNAPSHOT). 3.4.0 and later use 25565. 3.3.0-SNAPSHOT builds exist with both, and `config-version` is 2.7 on both sides, so neither tells them apart.
- Suggested test: after velocity.toml is generated, a port the user never set follows its `bind`.
- Status: fixed in fix/imports-and-versions (#231), with the mserve.json key `telemetry_port_assumed`. Proxies saved before it are not repaired (tests: `an_assumed_proxy_port_follows_the_generated_bind_once`, `a_chosen_proxy_port_does_not_follow_the_bind`).

## BUG-085 [medium] [likely] Stopping a server that is still starting can restart it
- Where: src/pages/server/hooks/use-server-runtime.ts and src/components/server-runtime-monitor.tsx (recovery also runs on `offline` when hasFlaggedBootFailure is true)
- What happens: if the server printed a Java version or nogui error before the user pressed Stop, the stop looks like a failed boot and recovery can start the server again.
- Trigger: start a server that prints such an error but keeps running for a moment, then click Stop before it exits.
- How to confirm: not run. Found by reading while fixing BUG-048.
- Suggested test: with the error flagged, a stop the user asked for ends in `offline` with no new start.
- Status: fixed in fix/launch-runtime-bugs (#207). The runtime event carries `stopRequested`, so a requested stop never counts as a failed boot.

## BUG-086 [low] [likely] The runtime monitor can skip recovery of a later boot crash
- Where: src/components/server-runtime-monitor.tsx (`everRunning` in the per-server recovery record)
- What happens: if a server page takes over a running server and the server stops while that page is open, the monitor can keep `everRunning: true`. A later boot crash then counts as a crash of a running server and is not recovered.
- Trigger: start a server, open its page, stop it there, leave the page, then have an auto-restart or wake fail on boot with a Java error.
- How to confirm: not run. Found by reading while fixing BUG-048.
- Suggested test: a boot crash after a stop that happened on the server's page is still recovered by the monitor.
- Status: fixed in fix/runtime-status (#232) (tests: the two under "after a server page had the server (BUG-086)").

## BUG-087 [low] [likely] Two other commands can write config files while the server runs
- Where: src-tauri/src/app/commands/config_files.rs (apply_server_properties); src-tauri/src/app/commands/networks.rs (write_server_network_file)
- What happens: the same gap as BUG-042. The security audit, MOTD and network writes (`forwarding.secret`, `paper-global.yml`) are only blocked by the UI while the server runs.
- Trigger: either command called while the server is online.
- How to confirm: not run. Found by reading while fixing BUG-042.
- Suggested test: both commands refuse and leave the file unchanged while the server runs.
- Status: fixed. Both commands stage the change in `.mserve-pending.json` while the server runs; `write_server_network_file` since feat/proxy-network-manager (#208).

## BUG-088 [low] [likely] An editor left open across a start can write back other old server.properties values
- Where: src/components/server-config-file-editor/use-managed-config-file.ts; write_managed_server_config_file in src-tauri/src/app/commands/config_files.rs
- What happens: BUG-071's fix keeps the RCON port and password, but a save still writes every other value as it was loaded. A `server-port` that mserve reassigned on start, or a key the server changed itself, goes back to the old value.
- Trigger: open the server.properties editor, start the server so its port is reassigned, stop it, then save an unrelated edit.
- How to confirm: not run. Found by reading while fixing BUG-071.
- Suggested test: a save after the file changed on disk keeps the changes the user didn't make, or asks the user to reload.
- Status: fixed in fix/server-properties-edits (#230) for server.properties: only the edited keys are applied to the file as it is now (tests: `a_save_keeps_what_changed_on_disk_since_the_editor_loaded`, `a_staged_save_leaves_out_what_changed_on_disk_since_the_editor_loaded`). Other files are BUG-125.

## BUG-089 [low] [likely] Changing a velocity.toml setting whose table is missing drops the file's comments
- Where: src/lib/toml-patch.ts (patchTomlText returns null for a new table); src/components/server-config-file-editor/toml-config.ts and src/lib/network-config-engine.ts then rewrite the whole file
- What happens: when an edit needs a table the file doesn't have, the patch gives up and the file is written again from its parsed values, without comments or layout. Since BUG-061's fix, the logging checkboxes can reach this through `[advanced]`.
- Trigger: a velocity.toml without an `[advanced]` table, then change a logging checkbox and save. Velocity's generated file has that table, so this needs a trimmed or hand-written file.
- How to confirm: not run. Found by reading while fixing BUG-061.
- Suggested test: patching in a key for a missing table appends the table and leaves the rest of the text unchanged.
- Status: fixed. Appending a missing table already worked since 8d8c1f6. fix/config-editor-validation (#224) covers files with a `[table.sub]` header (test: "appends a missing table to a file that has nested [a.b] tables (BUG-089)").

## BUG-090 [low] [likely] eula.txt, backup metadata, the server icon and .mserve-content.json are not written safely
- Where: src-tauri/src/app/support/core.rs (write_eula) and src-tauri/src/app/support/backups.rs (backup metadata) write in place; src-tauri/src/app/commands/config_files.rs (set_server_icon) and src-tauri/src/app/support/content_meta.rs use a fixed temp name and don't flush
- What happens: the same risk as BUG-039. A crash or full disk during the write can leave the file empty or cut off, and two writers can collide on one temp name.
- Trigger: interrupt one of these writes.
- How to confirm: not run. Found by reading while fixing BUG-039.
- Suggested test: each of them replaces the file through the shared `replace_file` helper, so the original stays intact when the write fails.
- Status: fixed in fix/safe-file-writes (#227), through `replace_file` (tests marked BUG-090 beside each write). Other unsafe writes are BUG-126.

## BUG-091 [medium] [likely] Builds marked RECOMMENDED are not treated as stable
- Where: src-tauri/src/app/commands/providers.rs (resolve_fill compares the build's channel with `STABLE` only)
- What happens: the download API for Paper, Folia and Velocity also marks builds `RECOMMENDED`. mserve stores such a build as unstable, and for a version that has both kinds it can pick an older `STABLE` build over a newer recommended one.
- Trigger: install Velocity 3.5.1, whose only build (615) was `RECOMMENDED` on 2026-12-15.
- How to confirm: the channel value was seen in the live API; mserve's result was not run. Found while fixing BUG-053.
- Suggested test: a `RECOMMENDED` build resolves as stable, and the newest of the `STABLE` and `RECOMMENDED` builds is picked.
- Status: fixed in fix/medium-bugs (#218). Covered by tests; not run with a real server.

## BUG-092 [low] [likely] Importing a Paper server drops its build number
- Where: src-tauri/src/app/support/mserve_config.rs (infer_version_from_jar_file)
- What happens: the Paper version of BUG-053. `paper-1.20.1-196.jar` is stored as `1.20.1`, so an imported server on the latest Minecraft version always gets "can't be compared" instead of an update offer.
- Trigger: import a Paper server with an older build of the latest version, then check for updates.
- How to confirm: not run. Found by reading while fixing BUG-053. Check the other providers whose jar names carry a build.
- Suggested test: importing `paper-1.20.1-196.jar` keeps build 196, and a newer build of 1.20.1 is offered.
- Status: fixed in fix/imports-and-versions (#231) for Paper, Folia and Purpur, also for servers imported earlier (tests: `a_paper_family_jar_keeps_its_build`, `an_already_imported_paper_server_gets_its_build_back`).

## BUG-093 [high] [confirmed] Backups and restores miss worlds kept in a world container
- Where: src-tauri/src/app/support/backups.rs (snapshot and restore only look for worlds in the server folder itself)
- What happens: a server that keeps its worlds in a subfolder (BUG-047: `world-container`, `--universe` and similar) gets backups without those worlds. With other contents selected the backup reports success. With only worlds selected it fails with "Nothing to back up". BUG-047's fix lists these worlds and adds a warning in the Backups tab, but doesn't back them up.
- Trigger: a Paper server with `world-container: worlds`, then create a backup.
- How to confirm: the current behaviour is pinned by `a_world_container_does_not_change_which_worlds_are_backed_up`, added with BUG-047. Not run against a real server.
- Suggested test: a backup of a server with a world container holds its worlds, a restore puts them back in the container, and backups made before the fix still restore.
- Status: fixed in fix/backup-data-loss (#204). Container worlds are backed up into `mserve-world-container/` and restored to the folder the server uses.

## BUG-094 [low] [likely] Memory limits in an argfile or environment variable silently override the Memory setting
- Where: src-tauri/src/app/commands/runtime.rs (split_custom_flags filters `-Xmx` / `-Xms` only from the flags as typed)
- What happens: typed memory flags are skipped with a console line, because mserve sets them itself. The same flags in an `@argfile`, `JDK_JAVA_OPTIONS`, `JAVA_TOOL_OPTIONS` or `_JAVA_OPTIONS` are not noticed, so the server can run with other limits than mserve shows.
- Trigger: custom flag `@user_jvm_args.txt` where that file contains `-Xmx8G`, with another value in the Memory setting.
- How to confirm: not run. Found by reading while fixing BUG-037. Check for each source whether it really wins over mserve's own flags. src-tauri/src/app/support/jvm_options.rs already collects them.
- Suggested test: a start with `-Xmx` in an argfile says so in the console.
- Status: fixed in fix/jvm-options (#228). Checked with Java 17, 21 and 25: an argfile in the launch flags and `_JAVA_OPTIONS` win, `JDK_JAVA_OPTIONS` and `JAVA_TOOL_OPTIONS` don't (test: `heap_sizes_that_beat_the_memory_setting_are_named`).

## BUG-095 [low] [likely] Forge and NeoForge's user_jvm_args.txt is never used
- Where: src-tauri/src/app/commands/runtime.rs (resolve_launch_argfile passes only win_args.txt / unix_args.txt)
- What happens: the installer creates user_jvm_args.txt for the user's own JVM options, and Forge's start script passes it. mserve doesn't, so edits to that file do nothing unless the user adds `@user_jvm_args.txt` to the custom flags.
- Trigger: add an option to user_jvm_args.txt of a Forge server and start it with mserve.
- How to confirm: not run. Found by reading while fixing BUG-037.
- Suggested test: the start args of a Forge server whose folder has user_jvm_args.txt include it, once, also when the user already added it by hand.
- Status: fixed in fix/jvm-options (#228). Decided: mserve passes the file and the Memory setting wins (tests: characterization_tests/jvm_args.rs).

## BUG-096 [medium] [likely] Custom flags lose a value that appears twice
- Where: src-tauri/src/app/support/mserve_config.rs (normalize_custom_flags drops every repeated entry)
- What happens: each flag and value is its own entry, and any entry seen before is removed. `--universe worlds --world worlds` becomes `--universe worlds --world`, so the server gets a flag without its value.
- Trigger: two custom flags with the same value, given as separate entries.
- How to confirm: not run. Found by reading while fixing BUG-047. `normalize_custom_flags_trims_and_dedupes` covers only whole repeated flags.
- Suggested test: `--universe`, `worlds`, `--world`, `worlds` keeps all four entries, while a repeated `--nogui` is still removed.
- Status: fixed in fix/medium-bugs (#218). Covered by tests; not run with a real server.

## BUG-097 [low] [likely] A world name set with a launch flag is ignored
- Where: src-tauri/src/app/support/world_folders.rs (level_directory reads only `level-name` from server.properties)
- What happens: `--world`, `-w` and `--level-name` override `level-name` on the server, but mserve doesn't read them, so datapacks go to a world the server doesn't load.
- Trigger: custom flags `--world survival`, then install a datapack.
- How to confirm: not run. Found by reading while fixing BUG-047. Check which flags each provider accepts.
- Suggested test: with `--world survival` in the custom flags, level_directory returns the `survival` folder.
- Status: fixed in fix/subfolder-worlds (#216). Same bug as BUG-114.

## BUG-098 [low] [likely] An escaped color code in the sleeping MOTD shows as a color in the preview only
- Where: src/lib/motd-format.ts (getStoredLiteralMotdValue doesn't decode `\u00A7`; the preview does, through decodeLegacyMotdText)
- What happens: `\u00A7a`, the form used in server.properties, previews as green text. For the sleeping MOTD it is stored and sent as typed, so players see the characters `\u00A7a`. A real `§a` is not affected.
- Trigger: paste a MOTD copied from server.properties into the sleeping MOTD field.
- How to confirm: not run. Found by reading while fixing BUG-035.
- Suggested test: `getStoredLiteralMotdValue('\u00A7aHello')` returns `§aHello`.
- Status: fixed in fix/motd-editor (#223), also for BungeeCord's config.yml (test: "literal MOTD store (sleeping MOTD, config.yml) (BUG-098)").

## BUG-099 [low] [likely] MiniMessage source mode ignores bold carried into line 2 when it limits the length
- Where: src/components/motd-editor.tsx (clampRawMiniMessageLine measures each line on its own)
- What happens: since BUG-036's fix the preview carries an open `<bold>` into line 2, but the length limit in source mode doesn't. Bold text is wider, so line 2 can be typed longer than fits.
- Trigger: a Velocity MOTD whose first line leaves `<bold>` open, then type a full second line in source mode.
- How to confirm: not run. Found by reading while fixing BUG-036.
- Suggested test: with `<bold>` open from line 1, line 2 is cut at the width of bold text.
- Status: fixed in fix/motd-editor (#223) (tests: src/components/motd-editor/source-clamp.test.ts).

## BUG-100 [low] [likely] Aligning a MiniMessage MOTD that uses `<newline>` only aligns the first line
- Where: src/lib/motd-format.ts (applyMotdAlignment splits on real line breaks only)
- What happens: `<newline>` also starts a new line in game, but alignment treats the text after it as part of line 1.
- Trigger: center `A<newline>B` in the Velocity MOTD editor.
- How to confirm: not run. Found by reading while fixing BUG-036.
- Suggested test: centering `A<newline>B` pads both lines.
- Status: fixed in fix/motd-editor (#223) (tests: "aligning MiniMessage lines split by <newline> (BUG-100)").

## BUG-101 [low] [likely] A failed firewalld reload leaves permanent rules that apply later
- Where: src-tauri/src/app/support/linux_firewall.rs (`--permanent --add-port` followed by `--reload`)
- What happens: the Linux side of BUG-044. If the reload fails, mserve reports an error, but the permanent rules stay and open the port at the next reload or reboot. Removing them blindly isn't safe: the rules carry no mserve name, so the user may have added the port themselves.
- Trigger: firewall setup on a firewalld system where `--reload` fails.
- How to confirm: not run. Found by reading while fixing BUG-044.
- Suggested test: when the reload fails, only ports that were not permanent before are removed again, or the error says the rule will apply later.
- Status: fixed in fix/ipv6-sleep-firewalld (#226). The error says the rule applies later and how to remove it. mserve doesn't remove it (test: `a_failed_reload_says_the_saved_rule_applies_later`).

## BUG-102 [low] [likely] A failed Force Kill of an externally started server still shows it as offline
- Where: src-tauri/src/app/commands/runtime.rs (force_kill_server_blocking, the adopted-server path), src/lib/server-controls.ts (forceKillServer sets `offline` in its catch)
- What happens: when `kill_process_tree` returns an error, the runtime entry is removed and `offline` is emitted anyway, although the server still runs. The comment there calls the record stale "either way", which only holds when the kill worked or nothing was listening. The user gets the error toast next to an offline status until the next runtime query adopts the server again.
- Trigger: on Windows, start a server as administrator outside mserve, let mserve adopt it, then click Force Kill from a non-elevated mserve (`taskkill` is denied).
- How to confirm: not run. Found by reading while cleaning up comments.
- Suggested test: when the kill fails, the runtime entry stays and no offline event is emitted.
- Status: fixed in fix/runtime-status (#232) (tests: `a_failed_force_kill_keeps_the_adopted_server_as_it_was`, and the BUG-102 cases in server-controls.test.ts).

## BUG-103 [low] [likely] A menu or select inside a Sheet or AlertDialog closes the whole overlay on click-away
- Where: src/components/ui/sheet.tsx (SheetContent), src/components/ui/alert-dialog.tsx
- What happens: the same Radix dismissable-layer issue fixed for Dialog in U3 (#136). An open modal dropdown sets `pointer-events: none` on the content, the press lands on the body, and the deferred outside-click closes the sheet or alert dialog as well as the dropdown. Neither has the guard U3 added to `DialogContent`.
- Trigger: open a Select or dropdown inside a sheet or alert dialog, then click another control in the same sheet. Nothing in the app is known to do this today.
- How to confirm: not run. Found by reading while fixing U3.
- Suggested test: the U3 dialog test, with a sheet that hosts a `FilterBar` or `Select`.
- Status: fixed in fix/ui-polish (#225) for Sheet. AlertDialog can't have it: Radix never closes it on an outside press (test: nested-layer-guard.test.tsx).

## BUG-104 [low] [confirmed] FilterBar's "Clear search" can't refocus the search input
- Where: src/components/filter-bar.tsx:75-78 (FilterBarSearchInput), src/components/ui/input-group.tsx:150 (InputGroupInput)
- What happens: `ref={inputRef}` is passed to `InputGroupInput`, a plain function component, so React warns "Function components cannot be given refs" and `inputRef.current` stays null. "Clear search" calls `inputRef.current?.focus()`, which does nothing.
- Trigger: any render of a `FilterBar` with a search box. The warning shows in every Vitest run.
- How to confirm: the React warning was seen in test output while working on U3. The focus loss follows from it.
- Suggested test: render a `FilterBar` with a search value, click "Clear search", and assert the search input has focus.
- Status: fixed in fix/ui-polish (#225) (test: the BUG-104 case in filter-bar.test.tsx).

## BUG-105 [medium] [likely] A sleeping server answers the status ping out of order, so the server list shows no ping
- Where: src-tauri/src/app/support/sleep_listener.rs (handle_connection status arm, echo_ping)
- What happens: after the handshake, the listener writes the status response without reading the client's Status Request (`[0x01][0x00]`). `echo_ping` then reads that request as the Ping and sends it back as `[0x01][0x00]`, which the client reads as a second, empty Status Response (id 0x00). The real Ping is never answered and is still unread when the socket closes, so the connection ends with a reset.
- Trigger: any server-list refresh while a server is sleeping.
- How to confirm: the server side follows from the code. What the client shows (ping "?" or an error, possibly a flaky entry) was not run. Found by reading while implementing U24 (#145).
- Suggested test: a fake client sends handshake(1) + Status Request + Ping (8-byte payload) and gets exactly one Status Response, then a Pong (id 0x01) with the same payload, then a clean close.
- Also reported by the U25 agent while implementing #182 (seamless wake off, the old listener's path).
- Status: fixed in fix/launch-runtime-bugs (#207). The sleep listener reads the Status Request, answers once and echoes the Ping.

## BUG-106 [low] [likely] Turning Auto-restart off in the Backups tab doesn't apply to the run in progress
- Where: src-tauri/src/app/commands/settings.rs (update_server_backup_settings), src-tauri/src/app/commands/runtime/start.rs:124 (reservation.auto_restart), src-tauri/src/app/support/supervisor/run_end.rs:142 (outcome.auto_restart)
- What happens: the Backups tab saves `auto_restart` straight to mserve.json while the server runs, and reports success. The run copied the value into its runtime at start, and the run-end check reads only that copy, so a crash later in the same run still auto-restarts (or, turned on mid-run, doesn't). The main settings form stages the same field as Pending since U15a (#169), so the two places now disagree on when the change takes effect.
- Trigger: start a server with Auto-restart on, turn it off in the Backups tab, then crash the server (or kill the JVM).
- How to confirm: follows from the code; not run. Reported by the U15a agent while implementing #169.
- Suggested test: start a fake-server run with `auto_restart: true`, call `update_server_backup_settings` with `auto_restart: false`, end the run unrequested after it was online, and assert no restart is scheduled. The fix is either updating the live runtime's `auto_restart` on save, or routing the field through pending settings like the main form.
- Status: fixed in fix/runtime-status (#232). The Backups tab no longer had the switch, but its save sent an old copy of the value. It doesn't any more. A change mid-run is Pending until the next start (test: `a_backup_settings_save_leaves_auto_restart_to_the_settings_form`).

## BUG-107 [low] [likely] The network canvas numbers "try #n" by position, counting backends left out of the try list
- Where: src/pages/network/nodes.tsx:157 (`try #{member.tryIndex + 1}`)
- What happens: `tryIndex` is a member's position among all members, including members with `inTry: false`. A backend that follows one left out of the try list shows a number one too high (two members in the try list can read "try #1" and "try #3"). The proxy's Network tab (U18, #177) ranks only the members in the try list, so the two views can disagree.
- Trigger: a network with three backends where the middle one is not in the try list.
- How to confirm: follows from the code; not run. Reported by the U18 agent while implementing #177.
- Suggested test: render the canvas node for the third member of `[inTry, !inTry, inTry]` and assert it reads "try #2". Reusing the Network tab's numbering from `src/pages/server/network-members.ts` would keep the two views in step.
- Status: fixed in fix/ui-polish (#225) (test: NetworkCanvas.test.tsx).

## BUG-108 [low] [likely] Sleep mode can't bind when server-ip is an IPv6 address
- Where: src-tauri/src/app/support/sleep_listener.rs:141 (`format!("{bind_host}:{}", params.server_port)`), resolve_bind_host and probe_host_for_bind
- What happens: the bind address is built as `host:port` without brackets, so a `server-ip` such as `::1` or `2001:db8::5` gives `::1:25565`, which does not parse as a socket address. The sleep listener fails to bind and the server can't sleep. `wait_for_port_release` probes the same unbracketed host.
- Trigger: set `server-ip` to an IPv6 address, turn on sleep mode, and let the server go idle.
- How to confirm: follows from the code; not run. Reported by the U25 agent while implementing #182.
- Suggested test: `resolve_bind_host` + the bind formatting with `server-ip=::1` produce `[::1]:<port>`, and a listener binds on it. Building a `SocketAddr` from the parsed `IpAddr` avoids the string formatting.
- Status: not a bug. Rust splits `::1:25565` at the last colon, so the bind works. fix/ipv6-sleep-firewalld (#226) adds a test (`an_ipv6_server_ip_can_be_bound_and_probed`).

## BUG-109 [high] [confirmed] Quitting mserve, or updating it on Windows, kills running servers without saving
- Where: src-tauri/src/app/window.rs (quit_app, confirm_close), the Windows installer run by the updater
- What happens: quitting ended mserve at once and its job object took every server with it, so whatever wasn't autosaved was lost. The tray's Quit gave no warning when the window was in the background. A Windows update install did the same after "Install anyway".
- Trigger: quit from the tray, or install an update, with a server running.
- How to confirm: read in the code.
- Status: fixed in fix/safe-quit-nested-worlds (#210). Both stop the servers, wait up to 5 minutes for saves and backups, and then go on. A real update install has not been run yet.

## BUG-110 [medium] [likely] Shutting down or signing out of the computer kills running servers without saving
- Where: no handling of `WM_QUERYENDSESSION`/`WM_ENDSESSION`; the Linux signal handler killed the servers
- What happens: Windows ended mserve, and the servers with it. On Linux, SIGTERM killed them.
- Trigger: shut down, restart or sign out with a server running.
- How to confirm: follows from the code; not run.
- Status: fixed in fix/safe-quit-nested-worlds (#210), `app/session_end.rs`. Tests send the messages to their own windows; a real shutdown is in list 7 of manual-tests-3.8.0.md.

## BUG-111 [high] [confirmed] Stop, Restart and Sleep force kill a server that needs more than 10 seconds to save
- Where: src-tauri/src/app/support/supervisor/run_end.rs (STOP_GRACE)
- What happens: a large or modded world was cut off mid-save, and the on-close backup was skipped.
- Trigger: stop a server whose save takes over 10 seconds.
- How to confirm: `a_quit_waits_longer_than_the_stop_grace` in the first version of #210 showed the kill.
- Status: fixed in fix/safe-quit-nested-worlds (#210). One 5 minute limit for every stop, with a console line after 30 seconds (test: `a_stop_slower_than_ten_seconds_is_not_killed`).

## BUG-112 [high] [likely] A main world kept in a subfolder is not listed or backed up
- Where: src-tauri/src/app/support/world_folders.rs, scan.rs, backups.rs
- What happens: with `level-name=maps/survival` the world was missing from the Worlds tab and from every backup.
- Trigger: set `level-name` to a path with a subfolder.
- Status: fixed in fix/safe-quit-nested-worlds (#210).

## BUG-113 [medium] [likely] Worlds in subfolders that aren't the main world are not listed or backed up
- Where: src-tauri/src/app/support/world_folders.rs, scan.rs
- What happens: a world a plugin keeps in a subfolder (`maps/arena`) is missing from the Worlds tab and from backups, with no warning.
- Trigger: a multi-world plugin that stores worlds in subfolders.
- How to confirm: follows from the code; not run.
- Suggested test: a server folder with `world/level.dat` and `maps/arena/level.dat` lists and backs up both.
- Status: fixed in fix/subfolder-worlds (#216). Worlds inside one or two folders (`a/b/world`) are listed and backed up; deeper ones are not found. Ones that look like copies are only named in the Backups tab. Not run with a real server.

## BUG-114 [medium] [likely] The Datapacks tab ignores the `--world` and `--level-name` launch flags
- Where: src-tauri/src/app/support/world_folders.rs (level_directory)
- What happens: the folder comes from server.properties only, so with either flag set datapacks are listed from, and installed into, a world the server doesn't load.
- Trigger: add `--world other` to the launch flags and open the Datapacks tab.
- How to confirm: follows from the code; not run.
- Suggested test: `level_directory` with the flag set returns the flag's world.
- Status: fixed in fix/subfolder-worlds (#216; test: "datapack_roots_follow_the_level_a_launch_flag_names").

## BUG-115 [medium] [likely] Worlds in a container outside the server folder aren't listed, and uploads go to the wrong folder
- Where: src-tauri/src/app/commands/items.rs, support/scan.rs
- What happens: the Worlds tab lists nothing for such a server, and an uploaded world lands in the server folder, which the server never reads.
- Trigger: `--world-container` with an absolute path elsewhere.
- How to confirm: follows from the code; not run.
- Suggested test: an outside container's worlds are listed, and an upload lands in it (or is refused with a reason).
- Status: fixed in fix/medium-bugs (#218). Covered by tests; not run with a real server.

## BUG-116 [low] [likely] A backup claimed just before a start can copy the world while the server boots
- Where: src-tauri/src/app/commands/runtime/start.rs
- What happens: the start waits for the backup slot first and reserves the server after, so a backup can slip into the gap.
- Trigger: a scheduled or manual backup in the moment between the two.
- How to confirm: follows from the code; not run.
- Suggested test: claim a backup between the wait and the reservation and assert the start waits for it.
- Status: fixed in fix/start-restart-races (#233). The start checks the backup slot again as it claims the server, and a backup gives way to a start (tests: `a_start_and_a_backup_beginning_at_once_never_both_go_ahead`, `a_backup_during_a_start_runs_once_the_start_is_over`, `a_manual_backup_is_refused_while_the_server_starts`).

## BUG-117 [low] [likely] Restarting a server whose start is still being prepared reports a failure
- Where: src-tauri/src/app/commands/runtime/stop.rs (restart_server_blocking)
- What happens: the restart doesn't cancel the start in progress. Its own start is refused with "Restart failed" while the first one carries on.
- Trigger: press Restart while the start waits for a backup or prepares files.
- How to confirm: follows from the code; not run.
- Suggested test: a restart during a start reservation ends with one running server and no error.
- Status: fixed in fix/start-restart-races (#233). A start in progress counts as the restart, and a cancelled one is waited for (tests: `a_restart_during_a_start_leaves_that_start_to_it`, `a_restart_after_a_cancelled_start_waits_for_it_to_wind_down`).

## BUG-118 [medium] [confirmed] "Clear all data" turns automatic error reports back on
- Where: src/lib/local-storage.ts (clearAppStorage)
- What happens: the opt-out was cleared with everything else, and reports are on by default.
- Trigger: turn error reports off, then use Clear all data.
- Status: fixed in feat/terms-privacy (#213; test: "leaves error reports off for someone who turned them off").

## BUG-119 [low] [confirmed] "Clear all data" leaves the playit.gg key and server statistics behind
- Where: src/pages/Settings.tsx (handleClearAllData)
- What happens: only localStorage is cleared. The key and `telemetry.db` stay. The privacy policy says so, but the button's name suggests otherwise.
- Trigger: connect playit.gg, then use Clear all data.
- Suggested test: clearing also disconnects playit.gg and empties the statistics.
- Status: fixed in fix/clear-all-data (#229) (tests: "Settings Clear all data (BUG-119)", `clearing_empties_and_shrinks_the_file_and_keeps_recording`).

## BUG-120 [medium] [likely] Error reports can contain IPv6 addresses
- Where: src/lib/sentry.ts (IPV4_PATTERN)
- What happens: only IPv4 addresses are replaced before a report is sent.
- Trigger: an error message that quotes an IPv6 address.
- Suggested test: `redact` replaces `2001:db8::5` and leaves `::1`, times and Java class names alone.
- Status: fixed in feat/terms-privacy (#213; tests: the `redact` cases in src/lib/sentry.test.ts).

## BUG-121 [low] [confirmed] Error text is hard to read on dark surfaces
- Where: src/index.css (`--destructive`), used as `text-destructive`
- What happens: the red meant for button backgrounds is too dark as text in the dark theme, for example on the Feedback page.
- Status: fixed in fix/ui-polish (#225). At least 4.5:1 on every dark surface it is used on (test: destructive-text.test.ts). Not checked by eye.

## BUG-122 [low] [confirmed] Every confirm dialog logs a React ref warning in development
- Where: src/components/ui/alert-dialog.tsx (AlertDialogOverlay)
- What happens: the overlay takes no forwarded ref, so React 18 warns "Function components cannot be given refs".
- Trigger: open any confirm dialog in a dev build.
- Status: fixed in fix/ui-polish (#225) (test: alert-dialog.test.tsx).

## BUG-123 [low] [likely] The sidebar's `outline` button variant draws no outline
- Where: src/components/ui/sidebar-menu.tsx
- What happens: it wraps an `oklch` variable in `hsl()`, so the shadow is invalid. Nothing uses the variant.
- Status: fixed in fix/ui-polish (#225). No test, since nothing uses the variant.

## BUG-124 [low] [confirmed] CI can fail with no code change when a new Rust version comes out
- Where: .github/workflows/ci.yml (`dtolnay/rust-toolchain@stable`)
- What happens: a new clippy lint fails the build. It happened with Rust 1.101 on 2026-12-24.
- Status: fixed in ci/pin-rust (#222). The three workflows use a fixed Rust version.

## BUG-125 [low] [likely] An editor left open can overwrite newer changes in velocity.toml, YAML, text files and whitelist.json
- Where: src-tauri/src/app/commands/config_files.rs (write_managed_server_config_file_blocking)
- What happens: BUG-088's fix covers server.properties. These files are written whole, so a change made on disk after the editor loaded the file is lost. While the server runs, a staged save keeps the server's version as `.bak`, except for whitelist.json, which saves live.
- Trigger: open the velocity.toml editor, change the file with another program, then edit a field.
- How to confirm: follows from the code; not run. Found while fixing BUG-088.
- Suggested test: a save after the file changed on disk keeps that change, keeps a `.bak`, or asks the user to reload.
- Status: fixed in fix/config-save-conflicts. Player lists merge row by row, and any other file that changed is kept as `<file>.bak` with a warning (tests: config_files/disk_changes.rs, `a_whitelist_save_keeps_a_player_the_running_server_added_since`).

## BUG-126 [low] [likely] The playit key, restored configs and copied or downloaded jars are not written safely
- Where: src-tauri/src/app/support/playit/secret.rs (write_secret), support/backups/restore.rs, support/core.rs (copy_jar_to_server_directory), support/download.rs (stream_to_file), support/pending_settings.rs (copy_pending_jar)
- What happens: the rest of BUG-090. An interrupted write can leave a cut-off file. A partial jar is then reported as "already exists". None is a simple swap to `replace_file`: the key needs mode 0600 on Linux, and jars are too big to hold in memory.
- Trigger: a crash or full disk during one of these writes.
- How to confirm: not run. Found by reading while fixing BUG-090. Check which `stream_to_file` callers pass a final path.
- Suggested test: a failed jar copy leaves no file at the destination.
- Status: fixed in fix/partial-file-writes. All of them go through `replace_file_with` or `copy_over` in core.rs. A jar an earlier version left cut off is not detected (tests marked BUG-126 beside each write).

## BUG-127 [low] [likely] Some players can't ping or wake a sleeping server over the other IP version
- Where: src-tauri/src/app/support/sleep_listener.rs (bind_sleep_listener)
- What happens: with `server-ip=::` on Windows the sleep listener takes IPv6 only, and without a `server-ip` it takes IPv4 only. The running server takes both. The seamless-wake relay already handles this with `bind_dual_stack` (wake_relay.rs).
- Trigger: let a server sleep, then join it over IPv6.
- How to confirm: partly checked while looking into BUG-108: an IPv4 client can't connect to a Rust listener on `[::]` on Windows.
- Suggested test: a listener with no `server-ip` answers on both 127.0.0.1 and ::1.
- Status: fixed in fix/sleep-dual-stack. The sleep listener and the wake relay share `bind_listener` in ports.rs (tests: `an_unpinned_listener_answers_over_both_ip_versions`, `a_wake_waits_for_the_port_on_both_ip_versions`, `a_port_held_by_mserves_own_listener_cannot_be_bound`).

## BUG-128 [low] [likely] A failed Stop or Restart on the server page always shows offline
- Where: src/pages/server/hooks/use-server-runtime-actions.ts (handleStop, handleRestart)
- What happens: the same fault as BUG-102. The error handler sets offline without asking the backend, although the server may still run.
- Trigger: click Stop for a server started outside mserve that has RCON off.
- How to confirm: not run. Found by reading while fixing BUG-102, whose fix asks for the state first.
- Suggested test: a refused stop shows the status the backend reports.
- Status: fixed in fix/failed-stop-status, also for a failed Start and a refused console `stop` on the server page. If the backend can't be asked, the page keeps the status it had (tests: the "(BUG-128)" block in use-server-runtime.test.tsx).

## BUG-129 [low] [likely] A select inside the backup settings drawer may close the drawer on click-away
- Where: src/components/ui/drawer.tsx (DrawerContent), src/components/backup-settings-drawer.tsx
- What happens: the drawer has no guard like the one Dialog and Sheet share since BUG-103 (use-nested-layer-guard.ts).
- Trigger: open the select in the backup settings, then click elsewhere in the drawer.
- How to confirm: not run. Found by reading while fixing BUG-103. Try it in the app first.
- Suggested test: the nested-layer-guard test with a drawer.
- Status: fixed in fix/drawer-and-sheet (test: the BUG-129 case in nested-layer-guard.test.tsx). Not checked in a real window.

## BUG-130 [low] [likely] Opening a sheet probably logs a React ref warning in development
- Where: src/components/ui/sheet.tsx (SheetOverlay)
- What happens: the same as BUG-122: the overlay takes no forwarded ref.
- Trigger: open any sheet in a dev build.
- Status: fixed in fix/drawer-and-sheet. The drawer's overlay had the same warning (tests: sheet.test.tsx, drawer.test.tsx).

## BUG-131 [low] [likely] Memory figures ignore an override of the Memory setting
- Where: src-tauri/src/app/commands/runtime/ (heap.rs, launch_args.rs) and the telemetry RAM percentage
- What happens: when an argfile or `_JAVA_OPTIONS` wins over the Memory setting, the console says so since BUG-094's fix, but the RAM percentage and what Auto RAM learns still use mserve's own heap size. `-XX:VMOptionsFile=` can override it without a console line.
- Trigger: set `_JAVA_OPTIONS=-Xmx8G` and start a server with 4 GB.
- How to confirm: not run. Found by reading while fixing BUG-094.
- Suggested test: with a winning `-Xmx8G`, the recorded maximum is 8 GB.
- Status: fixed in fix/memory-override-figures, checked with Java 17, 21 and 25. Auto RAM learns nothing from a run whose maximum is overridden (tests: `the_heap_size_that_beats_the_memory_setting_is_recorded`, `heap_sizes_in_a_vm_options_file_are_found`, `a_run_with_an_overridden_heap_is_not_learned_from`).

## BUG-132 [low] [likely] Importing a Fabric server drops the loader version
- Where: src-tauri/src/app/support/mserve_config/provider.rs
- What happens: the Fabric version of BUG-092. A newer loader reads "can't be compared" instead of an update offer.
- Trigger: import a Fabric server with an older loader, then check for updates.
- How to confirm: not run. Found by reading while fixing BUG-092.
- Suggested test: importing a Fabric server jar keeps its loader version.
- Status: fixed in fix/fabric-import-loader, also for servers imported earlier. The update check never ordered two loader versions either, so it offered no newer loader to any Fabric server. `fabric-server-launch.jar` names no version and still can't be compared (tests: `a_fabric_jar_keeps_its_loader_version`, `an_already_imported_fabric_server_gets_its_loader_back`, "offers a newer loader on the same Minecraft version").

## BUG-133 [low] [likely] The ops.json editor accepts levels Minecraft doesn't have
- Where: src/components/server-config-file-editor/json-config.ts (parseJsonCellValue)
- What happens: any number is saved, such as 9 or 1.5. Minecraft uses 0 to 4. The "row N" in messages can also be off when an empty row sits above.
- Trigger: type 9 as an op's level.
- How to confirm: follows from the code; not run. Found while fixing BUG-078.
- Suggested test: a level outside 0 to 4 is refused with a message naming the player.
- Status: fixed in fix/ops-levels-motd-width. A level outside 0 to 4 that was already in the file doesn't block other edits (tests: the "ops.json levels (BUG-133)" block in json-array-editor.test.tsx).

## BUG-134 [low] [likely] The message editor miscounts an escaped color code and an escaped `<newline>`
- Where: src/components/motd-editor/source-clamp.ts (clampRawLegacyLine), src/lib/motd-preview.ts
- What happens: in source view, a typed `\u00A7a` counts as 7 visible characters toward the line length. In MiniMessage, `\<newline>` is treated as a line break, though in game it is plain text.
- Trigger: type `\u00A7a` before a long line in source view.
- How to confirm: not run. Found by reading while fixing BUG-098 and BUG-100.
- Suggested test: `\u00A7a` takes no width in the length limit.
- Status: fixed in fix/ops-levels-motd-width. The length limit already handled an escaped `<newline>`; the preview and alignment didn't (tests: "legacy source length limit with typed escapes (BUG-134)", "escaped MiniMessage line tags (BUG-134)").

## BUG-135 [low] [likely] On Linux, a refused kill is reported as a success
- Where: src-tauri/src/app/support/process.rs (kill_process_tree)
- What happens: the result of the signal isn't checked. Hard to reach, since mserve normally can't find another user's process.
- Trigger: Force Kill a server that belongs to another user.
- How to confirm: not run. Found by reading while fixing BUG-102.
- Suggested test: killing a process that may not be signaled returns an error.
- Status: fixed in fix/failed-stop-status (tests: `a_refused_signal_is_an_error_and_the_rest_are_still_sent` with faked signals, `killing_a_tree_succeeds_also_once_it_is_gone` on Linux and macOS).

## BUG-136 [low] [confirmed] A network change can overwrite a newer config file, and doesn't say when a backup was kept
- Where: src-tauri/src/app/commands/networks.rs (write_server_network_file_blocking), src/lib/network/plan.ts (writeChange)
- What happens: the rest of BUG-125. With the server stopped, paper-global.yml, paper.yml and forwarding.secret are written without comparing them with the text they were planned from. For velocity.toml, a changed file is kept as `.bak`, but the network code drops the warning that says so.
- Trigger: change one of the files between the moment the plan reads it and writes it. That window is short.
- How to confirm: reproduced with tests on the unfixed code. A network write over each of the three files left no `.bak`, and a warning from the backend was never shown. Found by reading while fixing BUG-125.
- Suggested test: a network write over a changed file keeps a `.bak` and shows the warning.
- Status: fixed in fix/network-file-conflicts. The changed version is kept as `.bak`, also when the file was only created after the plan, and a toast names the server and the backup (tests: `a_file_changed_on_disk_since_it_was_planned_is_kept_as_a_backup`, `a_file_created_since_it_was_planned_is_kept_as_a_backup`, `the_network_s_own_writes_are_not_an_outside_change`, the "(BUG-136)" tests in network-sync.test.tsx and plan.test.ts).

## BUG-137 [low] [confirmed] An open velocity.toml editor can undo a network change staged for the next start
- Where: src-tauri/src/app/support/pending_settings.rs (stage_text_file)
- What happens: while a server runs, a second staged version of a file replaces the first without comparing them, and no `.bak` is kept.
- Trigger: with the proxy running, open the velocity.toml editor, change a server in the Network tab, then edit a field in the editor.
- How to confirm: reproduced with tests on the unfixed code. The network's staged text was gone with no `.bak`, both when the editor staged its own text and when it went back to the text on disk. Found by reading while fixing BUG-125.
- Suggested test: staging text that was loaded before another staged change keeps that change or a `.bak`.
- Status: fixed in fix/network-file-conflicts. The other staged version is kept as `.bak` with a warning. A backup no longer replaces an earlier one (`.2.bak` is next), so the next start can't overwrite it (tests: `a_change_staged_since_the_editor_loaded_is_kept_as_a_backup`, `going_back_to_the_file_keeps_a_change_staged_since_the_editor_loaded`, `a_start_does_not_replace_the_backup_of_a_staged_change`, `a_backup_never_replaces_an_earlier_one`).

## BUG-138 [low] [confirmed] The message editor can drop a typed line in MiniMessage source view
- Where: src/components/motd-editor/source-clamp.ts
- What happens: once the text before a `<newline>` or `<br>` is full, one more character there removes the tag and everything after it. Also, in `\x` only the `x` counts toward the length, though the game shows both characters.
- Trigger: a full first line followed by `<newline>` and more text, then type one more character in the first line.
- How to confirm: reproduced with tests on the unfixed code. A 44-character line before `<newline>World` lost `<newline>World` when one more character was added, and `\a` counted as one character. Found by reading while fixing BUG-134.
- Suggested test: an overfull line before `<newline>` is cut, and the text after the tag stays.
- Status: fixed in fix/motd-newline-vmoptions-gc. Only the text that doesn't fit is left out (tests: the "a full MiniMessage line (BUG-138)" block in source-clamp.test.ts).

## BUG-139 [low] [confirmed] A failed Start from a card shows offline, and a failed Sleep shows online
- Where: src/lib/server-controls.ts (startServer, sleepServer), src/pages/server/hooks/use-server-runtime-actions.ts (handleSleep)
- What happens: the same fault as BUG-128. A sleeping server whose start fails shows as offline, and "Server is not running" on Sleep shows as online.
- Trigger: start a sleeping server from its card with a Java that can't be used.
- How to confirm: reproduced with tests that fail `start_server` and `sleep_server` and report another state: the card showed `offline` for a sleeping server and the page `online` for a stopped one. Card Stop, Restart and Force Kill also guessed `offline` when the status request failed. Found by reading while fixing BUG-128.
- Suggested test: both show the status the backend reports.
- Status: fixed in fix/card-action-status (`a refused card action (BUG-139)` in server-controls.test.ts, `a refused Sleep or failed Start (BUG-139)` in use-server-runtime.test.tsx)

## BUG-140 [low] [confirmed] An interrupted world export leaves a cut-off zip under its final name
- Where: src-tauri/src/app/commands/items/world_export.rs (write_world_zip)
- What happens: the zip is written straight to the chosen name, so after a crash it looks like a finished export.
- Trigger: a crash or power loss during an export.
- How to confirm: reproduced with tests on the unfixed code: the zip was visible under its final name while cut off, a failed export deleted an earlier one of the same name, and an export into the world folder zipped itself. An ordinary error was already cleaned up. Found by reading while fixing BUG-126, which added `replace_file_with`.
- Suggested test: a failed export leaves no file under the final name.
- Status: fixed in fix/export-and-java-download. A crash can still leave a `.mserve-….tmp` file in the export folder (tests marked BUG-140 in items/world_export.rs).

## BUG-141 [low] [confirmed] A garbage collector set in a `-XX:VMOptionsFile=` still gets Auto RAM's G1 flags
- Where: src-tauri/src/app/commands/runtime/launch_args.rs (the collector check), support/jvm_options.rs (expand_vm_options_files, from fix/memory-override-figures)
- What happens: the BUG-037 case for this kind of file. Java should then refuse to start with two collectors.
- Trigger: Auto RAM, and `-XX:VMOptionsFile=opts.txt` where the file contains `-XX:+UseZGC`.
- How to confirm: reproduced with Java 17, 21 and 25: with the G1 flags and a file holding `-XX:+UseZGC`, `java -version` stops with "Multiple garbage collectors selected", and starts without the G1 flags. Failing tests showed that mserve added those flags. Found by reading while fixing BUG-131.
- Suggested test: with such a file, the start args contain no `-XX:+UseG1GC`.
- Status: fixed in fix/motd-newline-vmoptions-gc, also for a collector that clashes with Forge's `user_jvm_args.txt` (tests: `auto_heap_leaves_out_g1_when_a_vm_options_file_picks_another_collector`, `a_collector_clash_through_a_vm_options_file_is_found_too`).

## BUG-142 [low] [confirmed] Importing a Fabric folder can label it as Vanilla
- Where: src-tauri/src/app/support/mserve_config.rs (find_first_jar_file_name)
- What happens: without an mserve.json, the first jar in the folder decides the server type. In a Fabric folder that can be the vanilla `server.jar`.
- Trigger: import a Fabric server folder that has both `server.jar` and a Fabric launcher jar.
- How to confirm: reproduced with a folder holding a vanilla `server.jar` and a Fabric launcher named `start-fabric.jar`: the default config took `server.jar` as vanilla. `fabric-server-launch.jar` beside a jar that sorts earlier, such as `custom.jar`, lost the same way.
- Suggested test: a folder with both jars is imported as Fabric.
- Status: fixed in fix/fabric-import-type. A Fabric launcher, known by its file name or its main class, is picked first, else the first jar by name. A renamed launcher without "fabric" in its name is still not recognized (tests: `a_fabric_launcher_wins_over_the_vanilla_jar_beside_it`, `a_fabric_launcher_is_known_by_its_own_name`, `without_a_fabric_launcher_the_first_jar_by_name_is_taken`, `a_saved_jar_wins_over_a_fabric_launcher`).

## BUG-143 [low] [confirmed] One operator level stored as text turns every level into text
- Where: src/components/server-config-file-editor/json-config.ts (inferJsonColumns)
- What happens: if one entry in ops.json has `"level": "4"`, a save writes every level as text. What Minecraft does with that was not checked.
- Trigger: a hand-edited ops.json with one level in quotes, then save any edit.
- How to confirm: reproduced in a Vitest test: after ticking another op's bypass box, both levels were written as text. `bypassesPlayerLimit` had the same fault. Found by reading while fixing BUG-133.
- Suggested test: levels are always saved as numbers.
- Status: fixed in fix/ops-level-numbers. Text that is no number (or no true/false) is written back as it was (tests: the "ops.json values stored as text (BUG-143)" block in json-array-editor.test.tsx).

## BUG-144 [low] [confirmed] On Linux as root, a Force Kill could signal every process
- Where: src-tauri/src/app/support/process.rs (kill_process_tree)
- What happens: the process group is signaled with the negative PID, and for PID 1 that is -1, which means every process. It needs mserve to run as root and PID 1 to hold the server's port, for example in a container.
- Trigger: Force Kill in that setup.
- How to confirm: reproduced with a fake signal sender, so nothing real was signaled. PID 1 asked for -1, and PID 0 for 0, which is mserve's own process group. Found while fixing BUG-135.
- Suggested test: PID 0 and 1 are refused before any signal is sent.
- Status: fixed in fix/group-kill-guard. Force Kill then shows an error and the server keeps its state (test: `pid_0_and_1_are_refused_before_any_signal`).

## BUG-145 [low] [likely] Two Java downloads of the same version at once share one folder
- Where: src-tauri/src/app/commands/java_download.rs
- What happens: both extract into the same staging folder, so they can mix.
- Trigger: start the same Java download twice at once. Check whether the UI already prevents that.
- How to confirm: can't happen within one mserve. `DownloadClaim` (added before this entry) refuses a second download of the same major and is held through download, extraction and swap; every UI path uses that one command, and nothing else writes the staging folder. A second running mserve would not share the claim (nothing limits mserve to one instance); that was not tried. Found by reading while fixing BUG-126.
- Suggested test: a second download of the same version is refused, or uses its own folder.
- Status: cannot-reproduce (test: `a_second_download_of_the_same_major_is_refused_until_the_first_ends`).

## BUG-146 [low] [likely] A failed automatic restart after a crash always shows offline
- Where: src/components/server-runtime-monitor.tsx (startWith), src/pages/server/hooks/use-server-runtime.ts (handleCrash)
- What happens: the rest of BUG-139. When the retry after a boot crash can't start the server, both show `offline` without asking the backend.
- Trigger: a boot crash whose retry is refused, for example because the server was started again in the meantime.
- How to confirm: not run. Found by reading while fixing BUG-139.
- Suggested test: a refused retry shows the status the backend reports.
- Status: open

## BUG-147 [medium] [confirmed] Two mserve windows can run at once and work on the same files
- Where: src-tauri/src/app (no single-instance guard)
- What happens: nothing stops a second mserve. Claims such as the backup slot and a Java download are kept per process, so the two don't see each other's.
- Trigger: open mserve while it already runs, for example in the tray.
- How to confirm: reproduced with a debug build under its own app identifier. Launched twice, 10 s apart: two processes stayed up, each with a visible MSERVE window. Found while checking BUG-145.
- Suggested test: a second launch brings the first window forward and ends.
- Status: fixed in fix/single-instance (tests in src-tauri/src/app/single_instance.rs and single_instance/win.rs, chiefly `a_second_launch_is_turned_away_and_shows_the_first`, `of_launches_at_the_same_moment_one_starts` and `a_launch_takes_over_from_an_mserve_that_is_ending`). They cover the lock and the signal. Only run by hand on Windows: the real second launch ending, the window coming forward, during startup and from the tray, and a launch right after a force kill. Not run: one of the two as administrator, and the whole app on Linux.

## BUG-148 [low] [likely] Quitting mserve doesn't wait for a world export
- Where: src-tauri/src/app/commands/runtime/quit.rs
- What happens: a quit waits for servers, backups and restores, but not for an export. The export is lost, and its temp file stays in the export folder.
- Trigger: quit during the export of a big world.
- How to confirm: not run. Found by reading while fixing BUG-140.
- Suggested test: a running export counts as busy for a quit.
- Status: open

## BUG-149 [low] [likely] A world with a file over 4 GB can't be exported
- Where: src-tauri/src/app/support/backups/file_ops.rs (add_path_to_zip), src-tauri/src/app/commands/items/world_export.rs
- What happens: the zip entry is written without `large_file(true)`, which the zip crate needs for a file that big, so the export should fail.
- Trigger: export a world that holds such a file.
- How to confirm: not run. Found by reading while fixing BUG-140.
- Suggested test: a file over 4 GB gets the option (checked on the options, not with a real file).
- Status: open

## BUG-150 [low] [likely] Importing a folder can pick a leftover installer as the server jar
- Where: src-tauri/src/app/support/mserve_config.rs (find_first_jar_file_name)
- What happens: without a Fabric launcher the first jar by name is taken, and `fabric-installer-….jar` or `forge-…-installer.jar` sorts before `server.jar`.
- Trigger: import such a folder without an mserve.json.
- How to confirm: not run. Found by reading while fixing BUG-142.
- Suggested test: an installer is only picked when there is no other jar.
- Status: open

## BUG-151 [low] [likely] A Quilt server is imported as Vanilla
- Where: src-tauri/src/app/support/mserve_config/provider.rs
- What happens: mserve doesn't know Quilt, so the folder is labeled Vanilla and has no mods support. Quilt modpacks are already refused with a message.
- Trigger: import a Quilt server folder.
- How to confirm: not run. Found by reading while fixing BUG-142. Needs a decision: support Quilt, or say that it isn't supported.
- Suggested test: a Quilt folder isn't labeled Vanilla.
- Status: open

## BUG-152 [medium] [confirmed] A network change during a seamless wake run can leave proxy-protocol on
- Where: src-tauri/src/app/commands/networks.rs (read_server_network_file), src-tauri/src/app/support/wake_relay/server_files.rs
- What happens: during such a run, Paper's config on disk holds mserve's temporary `proxy-protocol: true`. A network change reads and stages that text, so the next start writes it as the user's own value, and players may not be able to join.
- Trigger: add a running Paper server that uses seamless wake to a network.
- How to confirm: reproduced with tests on the unfixed code. After a relayed run, a staged network change and the next start, paper-global.yml and paper.yml had `proxy-protocol: true` where the user had `false` or nothing. Found by reading while fixing BUG-136.
- Suggested test: the text read during a relayed run has the user's value.
- Status: fixed in fix/wake-relay-network-edit. Paper's config is read, staged and compared with the user's value, in the exact bytes the end of the run puts back (tests: `a_network_change_during_a_relayed_run_keeps_the_users_proxy_protocol`, `a_relayed_run_that_moved_paper_yml_keeps_the_users_proxy_protocol`, `undoing_a_network_change_during_a_relayed_run_leaves_nothing_staged`, `a_network_change_after_a_relayed_run_mserve_never_saw_end_keeps_no_backup`, `proxy_protocol_the_user_turned_on_stays_on`, `an_unreadable_relay_sidecar_leaves_the_text_as_it_is`).

## BUG-153 [low] [likely] A pending file that couldn't be applied later overwrites a newer save
- Where: src-tauri/src/app/commands/settings/pending.rs (apply_pending_before_save), its callers in config_files.rs and networks.rs
- What happens: a save on a stopped server applies the pending changes first. If a pending file fails to apply, it stays pending while the new save is written, and the next start puts the older text over it.
- Trigger: save a file while another program briefly holds it locked.
- How to confirm: not run. Found by reading while fixing BUG-137.
- Suggested test: after such a save, the next start keeps the newer text.
- Status: open
