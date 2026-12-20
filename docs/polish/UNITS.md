# Polish units (Dec 2026)

One unit = one PR. Status: `[ ]` open · `[~]` in progress · `[x] #PR` merged.
Item refs in brackets (`[A1]`, `[C11]`…) point back to the original brainstorm list,
so every idea is traceable to a unit (see the coverage table at the end).

Sizes: **S** small, one area · **M** a few hundred lines or one new IPC command ·
**L** backend + UI + design decisions.

## Conventions for every unit

- Project rules from [CLAUDE.md](../../CLAUDE.md) apply: no em dashes in UI copy, help
  slides use `bullets`, Windows + Linux both keep working, new IPC follows the
  **add-tauri-command** skill, `cargo fmt` + `clippy -D warnings` + `npm run test:run`.
- A new backend → frontend event gets added to the event list in CLAUDE.md.
- A new feature that needs RCON gets a row in the README's RCON table.
- New per-server files are dot-prefixed sidecars next to `mserve.json`, like the
  existing `.mserve-content.json`: `.mserve-pending.json`, `.mserve-toybox.json`,
  `.mserve-ip-bans.json`.
- The word is **Toybox** in UI and code (`toybox/`, `ServerToybox…`).

## Decisions from the interview

| Topic | Decision |
| --- | --- |
| RAM slider (Standard) | Soft cap at `min(16 GB, system − 4 GB)`, an "Allow more" link unlocks the real max. Advanced: full range. Beginner: unchanged (presets). |
| Memory percent | Percent of allocated heap, **uncapped** (111% is real), with a tooltip explaining Java's off-heap memory and a dashed "Allocated" line. |
| Pending settings | Everything, smart apply: mserve.json + server.properties staged and applied before next start; ops/bans/whitelist applied live by command where one exists; other config files staged whole-file. Rename, Location, Danger zone stay locked. |
| IP bans | Show the player name when mserve made the ban (sidecar), else the IP. IPs are **blurred** with a visibility toggle. |
| Connect slide | Tunnel / Port forward / Only my network. Tunnel without a playit.gg account: link inline on the slide, or skip and get prompted on the server page before first start. |
| Proxy Network tab | View + start/stop/open per backend. Membership editing stays on the main Server Networks page. |
| Toybox placement | Server tab after Statistics, non-proxy servers only. Same layout as Settings: left pane of grouped titles, right pane content. |
| Toybox audience | Everyone, same view (no tiering). |
| Toybox v1 scope | All four modules: World & rules, Players & everyone, Messages & timers, Fun & custom buttons. |
| Timers | Backend, persisted, run by the supervisor like auto-backups. |
| Whitelist prompt | Stays until handled by default. Per-server setting on the whitelist.json page: Off / Until handled / Auto-hide after 1 min. |
| Player tables | Key columns + expandable row, no horizontal scroll. |
| Sleep wake UX | Polish the current wake (U24), plus an opt-in **Seamless wake** relay for Paper/Purpur/Folia (U25). |
| Wake on ping | No. Only a join attempt wakes a sleeping server. |

## Confirmed after the interview

- **[C1]** The status to animate is the circle + label (e.g. "Online") on the Overview
  card (`components/server-status.tsx`, also used on server cards).
- **[C5b]** The MOTD spacing screenshot was received, and the fix is specified in U11.

## Order at a glance

```text
Wave 1 (quick fixes, any order):   U1 · U2 · U3 · U4 · U5 · U24
Wave 2 (wizard + shared widgets):  U6 · U7 · U8 · U9
Wave 3 (server settings):          U10 → U11 → (U12 · U13 · U14) → U15a → U15b
Wave 4 (dashboard + sleep):        U16 · U17 · U18 · U25
Wave 5 (Toybox):                   U19 → (U20 · U21) → U22 → U23
```

| ID | Branch | Size | Items | Depends on | Status |
| --- | --- | --- | --- | --- | --- |
| U1 | `fix/rcon-persistent-session` | M | B2 | none | [x] #139 |
| U2 | `fix/memory-percent` | S/M | D1, D2 | none | [x] #144 |
| U3 | `fix/modrinth-filter-dismiss` | S | D4 | none | [x] #136 |
| U4 | `chore/ui-polish-batch` | S | A4, B1, D3, D6 | none | [x] #138 |
| U5 | `feat/wizard-jar-reuse` | S/M | A1 | none | [x] #141 |
| U6 | `feat/java-runtime-labels` | M | A2 | none | [x] #153 |
| U7 | `feat/ram-soft-cap` | S/M | A3 | none | [x] #151 |
| U8 | `feat/wizard-connect-slide` | M | A5 | none | [x] #154 |
| U9 | `feat/server-status-transitions` | M | C1 | none | [x] #152, #157 |
| U10 | `feat/settings-regroup` | M | C8, C9 | none | [x] #161 |
| U11 | `feat/motd-editor-fixes` | S/M | C5 | none | [x] #160 |
| U12 | `feat/server-list-motd-everywhere` | M/L | C3, C4, C10 | U10, U11 | [x] #167 |
| U13 | `feat/sleep-mode-editable` | M | C6, C7 | U11 | [x] #165 |
| U14 | `feat/player-list-tables` | L | C11 | U10 | [x] #166 |
| U15a | `feat/pending-settings` | L | C2 | U10, U12, U13 | [x] #169 |
| U15b | `feat/pending-config-files` | L | C2 | U14, U15a | [x] #171 |
| U16 | `feat/export-folder` | S/M | D5 | none | [x] #180 |
| U17 | `feat/ban-ip-and-join-prompt` | M/L | B4, B5 (Ban-IP) | U1 | [x] #181 |
| U18 | `feat/proxy-network-tab` | M | E1 | U4 | [x] #177 |
| U19 | `feat/toybox-shell` | L | B3, B5 (pins), F1 | U4, U17 | [x] #185, #188 |
| U20 | `feat/toybox-world-rules` | M/L | F1 | U1, U19 | [x] #187 |
| U21 | `feat/toybox-players` | M | F1 | U19 | [x] #186 |
| U22 | `feat/toybox-messages-timers` | L | F1 | U1, U19 | [x] #190 |
| U23 | `feat/toybox-fun-custom` | M/L | F1 | U22 | [~] #191 |
| U24 | `fix/sleep-wake-polish` | S/M | G1 | none | [x] #145 |
| U25 | `feat/seamless-wake`, `feat/seamless-wake-ui` | L | G1 | U13, U15a, U24 | [x] #182, #183 |

---

## Wave 1: quick fixes

### U1 · RCON: one persistent session per server `[B2]`

**Root cause (not a display issue):** the telemetry loop already keeps one RCON
connection (`support/telemetry/tps.rs` `rcon_run`). Every other RCON user opens a fresh
connection per call and drops it, and Paper logs `Thread RCON Client … started` /
`shutting down` for each:
- `support/players.rs` `query_online_players`: the Players panel polls it every 15 s,
  again on every player-count change, and 1 s after each action.
- `commands/runtime/console.rs` (commands without stdin, `whitelist reload`) and
  `commands/runtime/stop.rs`.

**Fix**

- Add a shared `RconSession` (`Arc<Mutex<Option<RconClient>>>`) to `ServerRuntime`.
  Every RCON user clones it out under the brief `processes` lock, then does I/O on the
  session lock only (keeps the locking invariant).
- Lazy connect, reconnect once on failure (move `rcon_run`'s logic onto the session).
- Telemetry, players, console, whitelist reload and stop all go through it.
- The session is dropped at run end, on restart (new `generation`) and when RCON is
  turned off.

**Done when**

- A fresh Paper server shows exactly one `started` line after boot and one
  `shutting down` at stop. That pair is Paper's normal logging and is expected.
- Fake-server test: N telemetry polls + M player queries = 1 accepted connection.

### U2 · Memory: honest percent, toggle on the chart `[D1, D2]`

**Root cause:** `process_metrics.rs` sums the RSS of the whole Java process tree and
divides by `-Xmx`, then `clamp_percentage` caps it at 100. RSS includes off-heap memory
(metaspace, code cache, thread stacks, GC, direct buffers), so 10–30% over `-Xmx` is
normal. That is why it showed "100% 3412mb / 3072mb".

**Fix**

- Backend: stop clamping RAM percent (keep a sanity bound like 999). CPU keeps its
  clamp. Old history points stay at ≤100; no migration.
- Statistics: move the unit toggle from the top of the tab into the **Memory** chart
  card header. Labels: **Percent / Value**. Persist the choice in localStorage.
- The memory badge follows the toggle for every tier (today Standard+ ignores it).
- Info tooltip: "Java uses some memory outside its heap, so 100–130% is normal."
- Dashed "Allocated" reference line in both modes. Percent Y-axis is
  `[0, max(100, dataMax rounded up)]`.
- No known heap (an adopted external server): Value only, toggle hidden.

**Done when:** the fresh Paper case reads ~111%, and the high-RAM alert
(1.2 × heap + 1 GB) is unchanged.

### U3 · Modrinth dialog closes when a filter dropdown loses focus `[D4]`

**Cause:** the filter dropdowns (`components/filter-bar.tsx`) render in a portal outside
the Modrinth `Dialog` (`components/modrinth/modrinth-browser-dialog.tsx`). A click
outside an open dropdown is also treated as an outside click by the dialog, so both close.

**Fix:** in `DialogContent`'s `onInteractOutside` / `onPointerDownOutside`, ignore events
whose target is inside popper or menu content (or while a child menu is open). Check
`jar-browser/jar-version-selector-pane.tsx` (also a `FilterBar` inside a modal) for the
same issue. Clicking outside an open dropdown closes only the dropdown.

**Done when:** a component test opens a filter, clicks the search input, and the dialog
stays open.

### U4 · UI polish batch `[A4, B1, D3, D6]`

- **[A4] Whole card toggles.** `ToggleCard`: a click anywhere on the card toggles it,
  except on `titleAddon` (help button) and child controls (`DurationPicker`, inputs).
  Keyboard/focus stays on the checkbox. Shared component, so the wizard and server
  settings both get it.
- **[B1] Collapsible Details.** Overview "Details" heading gets a chevron on the right
  and collapses with the same height animation as the settings layout. The collapsed
  state is remembered in localStorage. The existing "Show server details" preference
  still decides whether the block exists at all.
- **[D3] Tab order.** Overview, Settings, Statistics, Plugins/Mods, Worlds, Datapacks,
  Backups. Fix both `SERVER_TABS` and `getAvailableServerContentTabs` in
  `server-content-tabs.tsx`; today they disagree. U18 and U19 insert Network and
  Toybox later.
- **[D6] Backups box.** The top summary box in `server-backups-tab.tsx` drops its border
  and uses the Card surface (`bg-card dark:bg-secondary/40`), consistent with the
  backup cards below it.

### U5 · Wizard: don't re-download the same jar `[A1]`

**Today:** going back keeps `form.file`, but clicking the same version row again
downloads a new copy (`foo-1.jar`, `foo-2.jar`…) and orphans the old one in
`scratch_dir("jar-downloads")`, which is never cleaned.

**Fix**

- Record which row produced the jar: `downloadedJar: { provider, version, build, path, sha }`
  in the create-server context.
- Same row selected again and the file still exists (hash re-checked when known): reuse it.
  Continue is instant, no progress bar.
- A different row: delete the previous temp jar, then download.
- On return to the slide, preselect the row that produced the jar.
- Cleanup: delete the temp jar after a successful create, and sweep `jar-downloads`
  entries older than 24 h at app start.

### U24 · Sleep wake polish `[G1]`

**What happens today** (`support/sleep_listener.rs`): a join attempt gets a login
Disconnect ("Waking the server up… Rejoin in ~30 seconds") and then the server starts.
Players often see a connection error instead, for two reasons:
- **Lost message:** the listener answers right after the handshake, without reading the
  client's Login Start packet, then closes the socket. Closing with unread data sends a
  TCP reset, which can make the client discard the Disconnect and show a generic error.
- **Startup gap:** the listener frees the port before any pre-start work, so the port is
  closed for the whole startup. During that time the list shows "Can't connect to
  server" and a rejoin gets "Connection refused: getsockopt".

**Fix**

- **Graceful kick:** read the Login Start (bounded, short timeout), send the Disconnect,
  flush, shut down the write side, and wait briefly for the client to close before
  dropping the socket. This applies to transfer intent (3) too.
- **Learned estimate:** record each server's start time (spawn → online), averaged over
  the last 5 starts. The message reads "Rejoin in about N seconds", rounded up to 5 s;
  with no history it stays at 30.
- **Shorter gap:** split the start path into prepare (Java resolution, pending settings
  from U15a, RCON provisioning, port checks that ignore our own listener) and spawn.
  Run prepare while the listener still holds the port, then release, wait for the
  release, and spawn right away.

**Done when**

- A test client that sends handshake + Login Start reads the whole Disconnect packet
  and then a clean close.
- A manual check with a real 1.21.x client shows the message.
- A short "Can't connect" window during Java's own startup is expected here; U25
  removes it.

---

## Wave 2: wizard and shared widgets

### U6 · Java runtime: tell identical versions apart `[A2]`

Global component (`java-runtime-select.tsx`), used by the wizard, server settings and
global settings.

- **Backend:** add `vendor` to `JavaRuntimeInfo`, read from `IMPLEMENTOR` in the
  `release` file that `read_release_info` already parses.
- **Backend:** de-duplicate entries that are the same runtime: same canonical path, or
  the same Java home reached through a launcher shim such as Windows'
  `Common Files\Oracle\Java\javapath`.
- **Label rule:** group by major version. Only inside a group with more than one entry,
  add differentiators in this order and stop as soon as every label is unique:
  1. Architecture: `x64` / `x86 (32-bit)` / `arm64`
  2. Full version: `25.0.1` vs `25.0.2`
  3. Vendor: Temurin, Oracle, Zulu, Microsoft, Liberica…
  4. Source: "Downloaded by mserve", "JAVA_HOME", "PATH", "Installed"
  5. Install folder, shortened (last resort)
- Example: `Java 25 · x64 · Temurin`. The compatibility tag (Recommended/Compatible/Too
  old) is unchanged.
- A tooltip always shows full version, vendor, arch and path, even when the label needs
  no differentiator.

**Done when:** a unit-tested pure `buildJavaRuntimeLabels(runtimes)`.

### U7 · RAM soft cap for Standard `[A3]`

- `RamSliderField` at Standard tier: the slider ends at
  `softMax = min(16, hardMax, system − 4)` GB, and marks are filtered to the soft max.
- A small "Allow more" link under the slider extends to the real max, with the existing
  instability warning near the top.
- An existing server whose RAM is already above `softMax` opens unlocked.
- Advanced: full range, no link. Beginner: presets only, unchanged. Auto RAM unaffected.
- Applies wherever the slider appears (wizard RAM slide, server General settings).

### U8 · Wizard slide: "How will others connect?" `[A5]`

- New slide `connect` after Backups, before Review. Add it to both the flow map
  (`create-server-flow.ts`) and the slide array (`CreateServer.tsx`). It also appears
  for proxies; the step after RAM already differs for proxies (no Backups slide).
- Three choice cards. Nothing is preselected; Continue unlocks once one is picked.
  - **Tunnel (playit.gg):** "Works without touching your router." No linked account
    shows an inline "Link playit.gg" button (reuse `use-playit-account`). It can be
    skipped.
  - **Port forwarding:** a "Let mserve try UPnP automatically" checkbox (default on),
    plus a "Manual setup guide" link to the hosting setup page (`/setup`).
  - **Only my network for now:** "Change this anytime in Settings > Network."
- A help button opens the `connecting` / `port-forwarding` help topics, and the slide
  links to `/setup`.
- **On create:** write `hosting_choice: "tunnel" | "port-forward" | "local"` to
  mserve.json, call `set_server_upnp` for port forward, and call `set_server_tunnel`
  only if the playit account is linked.
- If the user chose tunnel but no account is linked, the Overview and Settings > Network
  show "Link playit.gg to finish tunnel setup" until it's linked or the choice changes.
- The Review slide shows the choice.

### U9 · Server status: smooth transitions `[C1]`

`components/server-status.tsx` renders six different DOM subtrees, with varying label
widths, a Tooltip wrapper only when online, and a conditional TPS line. That is the
source of the shifts.

**Fix**

- One stable structure for every state: a fixed-size glyph slot, a label slot whose
  width is the widest label (all labels stacked in one grid cell, only the current one
  visible), and a reserved TPS/sub-line slot.
- Cross-fade the glyph and label with `AnimatePresence`, about 180 ms. Colors
  transition. The spinner fades in and out instead of swapping.
- One Tooltip wrapper for every state.
- Respect `prefers-reduced-motion`.

**Done when:** cycling offline → starting → online → stopping → offline (and crashed,
sleeping) on the Overview card moves nothing next to it, at every size variant.

---

## Wave 3: server settings

### U10 · Settings sections regroup `[C8, C9]`

- **Telemetry & RCON** replaces "Provider & Telemetry": the supported-telemetry
  checkboxes, the telemetry host/port (Advanced) and the RCON toggle with its warning.
  The RCON part is hidden for proxies; visibility stays Standard+.
- The old **RCON** section is deleted.
- **Java & Provider** replaces "Java": the Java runtime, flags and start command, then
  the Provider grid (Advanced only, as today).
- **Network** merges Tunnel + Router forwarding as two subsections on one page, plus the
  U8 "finish tunnel setup" prompt.
- Old hashes redirect (`#provider-telemetry`, `#rcon` → `#telemetry-rcon`;
  `#tunnel`, `#upnp` → `#network`; `#java` → `#java-provider`).
- Update every internal link (overview tunnel chip, security audit fixes, help topics)
  and the docs that say "Settings > RCON" (README, CLAUDE.md).

### U11 · MOTD editor fixes `[C5]`

- **[C5a] Align the current row only.** Pass the editor's `activeLine` to
  `applyMotdAlignment` and pad only that line. Both lines are still parsed together
  because line 2 inherits bold from line 1. With no caret in the editor, it aligns the
  first line.
- **[C5b] Spacing.** The preview uses generic Tailwind sizes instead of the vanilla
  server-list grid:

  | | Vanilla at GUI scale 2 | Today |
  | --- | --- | --- |
  | Font size | 16 px (8 px glyphs × 2) | 14 px `text-sm` (off the pixel grid, so the font renders blurry/uneven) |
  | Line pitch | 18 px (9 × 2) | 24 px `leading-6` |
  | Gap between icon and text | 6 px (3 × 2) | 12 px `gap-3` + `pl-1.5` on every line |
  | Top offsets | name at +2 px, MOTD line 1 at +24 px, line 2 at +42 px, so the three rows fill the 64 px icon height | rows drift below the icon |
  | Player count + ping bars | on the name row, right-aligned | same |

  Fix:
  - Lay the preview out on vanilla's grid (vanilla's entry: icon 32 px, text at x + 35,
    name at y + 1, MOTD at y + 12 and y + 21), scaled by 2.
  - Move the editing affordances (caret padding, the remaining-characters hint) out of
    the text flow so they don't shift it.
  - Re-check the 264 px width budget in `motd-style.ts` against the same geometry.
  - Compare against the screenshot (icon, `10.0.0.198`, `0/20`, a red bold italic
    underlined line, a gray line): the text rows should sit flush with the icon's top
    and bottom.
- **[C5c] Background.** Remove the dirt texture (`motd-background.ts`) and use solid
  black. Delete the now-unused generator and its test.
- **[C5d] Color picker.** Custom color pickers match the other toolbar buttons'
  height (24 px, `icon-xs`); they are about 40 px today.

### U12 · Smart MOTD editor in Server list for every server type `[C3, C4, C10]`

- **[C3]** Remove the standalone "Server icon" row; the icon tile inside the MOTD editor
  (click or drop) is the one place. Proxies get the tile too, writing their own
  `server-icon.png`.
- **[C4] Velocity:** full MOTD editor in MiniMessage format, saved to `velocity.toml`
  `motd` through the existing `patchTomlText`.
- **[C4] BungeeCord:** MOTD editor in legacy `&` format, saved to `config.yml`
  `listeners[*].motd`. Needs a minimal line-level YAML patch, applied to every
  listener, with a note when there is more than one.
- **[C10] server.properties editor:** `motd` becomes a plain text input (the stored,
  escaped string). Same for `motd` in the velocity.toml editor. The smart editor lives
  only in Server list.

### U13 · Sleep mode always editable `[C6, C7]`

- **[C6]** The idle-time picker and sleeping MOTD no longer depend on "Sleep when no one
  is playing". Add a hint: "Used whenever the server sleeps, automatically or when you
  press Sleep."
- The section saves directly even while the server runs. First verify the supervisor and
  sleep listener read these values from mserve.json when sleep starts; if not, make
  them do so. No pending state needed here.
- **[C7]** The sleeping MOTD uses the same `MotdEditor` as Server list, with the icon
  tile (same `server-icon.png`) and the title line.
- **Backend:** the sleep listener's status response currently has **no favicon**. Add
  `server-icon.png` as a base64 `data:image/png` favicon, read when sleep starts.

### U14 · Player list tables (ops, whitelist, bans) `[C11]`

**Add by name**

- The UUID is optional when saving a row. New command
  `resolve_player_profiles(directory, names[])` returns the canonical name + UUID,
  tried in order:
  1. The server's `usercache.json`.
  2. If `online-mode=false` **and** the server is not a backend behind a forwarding
     proxy: the offline UUID (v3 of `OfflinePlayer:<name>`).
  3. The Mojang profile API (through `support/download.rs` `http_client`).
- An unknown name shows an inline row error ("No Minecraft account named …").
- **Defaults filled in:**
  - ops: `level` = the server's `op-permission-level` (default 4), `bypassesPlayerLimit` = false.
  - bans: `created` = now, `source` = "mserve", `expires` = "forever",
    `reason` = "Banned by an operator.".

**Layout (no horizontal scroll)**

- Visible columns: Name, plus Level + Bypass for ops, or Reason + Expires for bans.
  banned-ips shows IP, Reason, Expires.
- UUID (monospace + copy), Created and Source move into an expandable row.
- Short no-wrap headers: "Bypass limit" with a tooltip for the full meaning.
- Checkboxes sit in an input-height cell with a larger hit area, so they line up with
  the text inputs.
- Remove becomes an icon button with a destructive hover/focus state that has real
  contrast in dark mode; "Mass remove" stays.
- IPs in banned-ips.json are blurred with a visibility toggle (the shared component from
  U17; whichever unit lands first builds it).

### U15a · Pending settings: app settings + server.properties `[C2]`

- While a JVM runs (starting, online, stopping, running-external), saving no longer
  fails. The change is **staged** in `.mserve-pending.json`
  (`{ mserve: {field: value}, properties: {key: value}, files: {...} }`).
- With no JVM running (offline, crashed, a stopped sleep), it saves directly, as today.
- **Applied by the backend** in the start path right before spawn and before RCON
  provisioning, so it also covers restart, auto-restart, wake from sleep and an app
  restart in between. server.properties merges key by key, so the server's own rewrite
  of the file is safe.
- After applying, the backend writes a `system` console line ("Applied 3 pending
  settings.") and clears the file.
- **Still locked while running:** server name (renames the folder), Location, Danger
  zone, Sync mserve.json. Jar update/swap becomes pending.
- **UI**
  - Changed fields show a "Pending" badge. A banner at the top of Settings reads
    "N changes apply on the next start", with **Restart now** and **Discard**.
  - The sidebar marks sections that have pending changes.
  - The save toast while running: "Saved. Applies on the next start."
- New commands: `stage_server_settings`, `get_pending_settings`,
  `discard_pending_settings`. The frontend refetches on `server-runtime-state`; no new
  event.

### U15b · Pending settings: config files `[C2]`

- **Live by command** (nothing to stage):
  - whitelist: already live.
  - ops.json: add/remove → `/op`, `/deop`.
  - banned-players: add/remove → `/ban <name> <reason>`, `/pardon`.
  - banned-ips: `/ban-ip`, `/pardon-ip`.
- **Staged** (no command exists): ops `level` / `bypassesPlayerLimit`, a ban with a
  non-forever expiry. These go into `.mserve-pending.json` as row-level changes, merged
  into the file at the next start.
- **Other files** (YAML, TOML, other JSON) are staged whole-file with the base hash. At
  apply time, if the server changed the file since it was staged, its version is kept as
  `<file>.bak` and a `system` line says so.
- **Backend:** `config_files.rs` stops refusing these writes while active ("Stop the
  server before changing …") and stages them instead.

---

## Wave 4: dashboard

### U16 · Export to a chosen folder `[D5]`

- New global setting in Settings > Data & storage: **Export folder**. Browse + Reset,
  following the servers-root pattern.
- `null` means the OS Downloads folder, resolved through Tauri's `download_dir()` (handles
  localized and redirected Downloads; the backend currently hard-codes
  `home/Downloads`).
- The Worlds button reads **Export to {last folder name}**, e.g. "Export to Downloads".
- `export_server_world` takes an optional `exportDir`. The success toast shows the path
  with a "Show in folder" action.
- A missing custom folder shows an error toast linking to the setting; the default
  folder is created if missing.

### U17 · Ban-IP + "not whitelisted" join prompt `[B4, B5]`

**Ban-IP**

- New per-player action under Ban, with a confirm dialog: `ban-ip <name>`.
- Afterward, mserve reads the new entries in `banned-ips.json` and records `ip → name`
  in `.mserve-ip-bans.json`.
- The Banned section merges `banned-players.json` + `banned-ips.json`. An IP ban reads
  "Steve · IP banned" when the name is known, else the IP.
- IPs are blurred by default, with an eye toggle in the section header. The reveal
  resets when you leave the page.
- Unban runs `pardon-ip <ip>`.
- `get_online_players` returns `ipBans: [{ ip, name? }]`.

**Join prompt**

- The "not whitelisted" console detection (`lib/console-events.ts`) already exists, but
  only feeds the beginner activity feed. Run it for every tier on live `server-output`
  lines.
- The Players panel shows a row: "Steve tried to join (not whitelisted)", with
  **Add to whitelist**, a dismiss ×, and a small **Whitelist** link to
  `settings#whitelist-json`.
- The row appears as the console line arrives (well under 5 s) and pulses the accent
  color for 5 s, honoring reduced motion. A repeat attempt re-pulses the same row.
- It clears on add, dismiss or server stop.
- **Setting:** mserve.json `whitelist_join_prompt: "until-handled" | "auto-hide" | "off"`
  (default until-handled). It is shown on the whitelist.json settings page above the
  table and applies live; it is not pending.

### U18 · Proxy "Network" tab `[E1]`

- Proxy servers get tabs: Overview, **Network**, Settings, Statistics, Plugins.
- **Header:** the network name + "Open in Server Networks", which navigates to `/network`
  with `state.networkId`.
- **One row per member** of the network whose `proxyServerId` is this server:
  - a status dot, name, provider + version, players `x/y`, `host:port`, and an
    "In try list #n" badge;
  - **Open** (server page) and **Start/Stop** buttons, reusing the logic in
    `start-network-dialog.tsx`.
- No canvas, one layer only.
- **Empty state:** "This proxy isn't part of a network yet", with a "Create a network"
  link to `/network`.
- Extract `StatusDot` / `Metric` from `pages/network/nodes.tsx` into shared components
  instead of copying them.

### U25 · Seamless wake (opt-in) `[G1]`

**Setting:** a "Seamless wake" checkbox in Sleep mode, off by default. Only for
Paper/Purpur/Folia (they support the PROXY protocol), and not for servers that are a
member of a network (the proxy is already in front). Hidden or disabled with a reason
elsewhere.

**How it works:** mserve holds the public port for the whole managed run, and the
server listens on an internal loopback port.
- **Sleeping:** pings get the sleeping MOTD + icon (U13).
- **Join while sleeping:** mserve starts the wake and **holds** the connection,
  buffering the handshake + Login Start. Once the server answers a status ping on the
  internal port, mserve connects, sends a PROXY v2 header carrying the player's real
  address, replays the buffered bytes, and relays both ways. The player sits on
  "Connecting…" and gets in without rejoining.
- **Pings during the wake:** "Waking up… about N s" (the U24 estimate).
- **Hold timeout:** about 25 s, because the client gives up around 30 s. After that,
  fall back to the U24 graceful kick.
- **Online:** every connection (status too) is relayed transparently, so the real MOTD
  and player count show.
- **Server config:**
  - At start, mserve writes `server-port` = internal port, `server-ip=127.0.0.1`, and
    `proxies.proxy-protocol: true` in Paper's global config (older Paper:
    `settings.proxy-protocol` in paper.yml).
  - At run end it restores the user's values. mserve.json keeps the public port as the
    source of truth, and the UI always shows the public port.
- **Backend:** a new `support/wake_relay.rs` (tokio listener + `copy_bidirectional`)
  takes over the sleep listener's job for these servers.
  - Runtime state separates the public port from the internal one, so port probes,
    status pings, RCON and telemetry use the internal port, while firewall, UPnP and
    playit keep pointing at the public one.
  - On a manual stop the relay releases the public port.

**Done when**

- Fake-server tests: the PROXY header arrives with the client's address, and a held
  join is forwarded after a delayed backend start.
- Timeout fallback: the client gets the kick.
- Gated real-Paper E2E: a join during sleep lands in the world, and `ban-ip` sees the
  real IP.
- The README documents the setting and its limits (all game traffic goes through
  mserve; boot over ~25 s falls back to rejoining).

---

## Wave 5: Toybox

**Shape:** a server tab after Statistics (non-proxy). The page uses the same
`SettingsLayout` as Settings: grouped titles in the left pane, the content on the right,
and hash deep links. The left pane is sorted into four groups:

| Group | Sections |
| --- | --- |
| World | World · Game rules |
| Players | Players · Everyone |
| Events | Messages · Timers & schedules · Fun |
| Yours | Custom buttons |

**Shared rules**

- **Actions:** every action comes from one registry (`lib/toybox/actions.ts`): id,
  section, label, inputs, command builder, `minVersion`, needs-a-player, confirm, and
  pinnable.
- **Pins:** the Overview panels render the **pinned** actions. Pins and the Toybox data
  are per server, in `.mserve-toybox.json`.
- **Commands:** they go out over stdin when mserve started the server, else the U1 RCON
  session. Values are read (gamerules) over RCON.
- **Offline server:** actions are disabled with "Start the server to use the Toybox".
  Timers, schedules and custom buttons stay editable.

### U19 · Toybox shell + pinning `[B3, B5 pins, F1]`

- **[B3]** The Overview World block becomes the **Toybox - World** panel, and the Players
  panel is its pinned player actions.
- Both panel headers get a small **Open Toybox** link that deep-links to the matching
  section.
- The Toybox tab, layout, action registry and the pins sidecar
  (`get_server_toybox` / `set_server_toybox`).
- Each action card has a pin toggle.
- **Default pins** (used when the sidecar is missing) are exactly today's panel plus
  Ban-IP:
  - World: Day, Night, Clear weather, Save world, Keep items, Broadcast.
  - Player: op/deop, whitelist, game mode, heal, lightning, kick, ban, ban-IP.
- Migrate the existing panel actions into the registry (`lib/player-actions.ts`).
- Sections for later units are hidden until they land.

### U20 · Toybox: World + Game rules `[F1]`

- **World**
  - Time presets (sunrise, day, noon, sunset, night, midnight) + a 0–24000 slider.
  - Freeze time.
  - Weather (clear, rain, thunder) with a duration.
  - Difficulty.
  - World border: size, center, warning distance.
  - Save world.
- **Game rules:** a curated list of toggles and numbers showing live values: keep items,
  mob griefing, fire spread, mob spawning, daylight and weather cycle, sleep %, natural
  regeneration, death messages, and so on.
- **Backend:** new `get_gamerules(directory, names[])`, which generalizes today's
  keepInventory probe. It resolves each rule's name per version (camelCase vs
  snake_case).

### U21 · Toybox: Players + Everyone `[F1]`

- **Players** (pick a player)
  - op, game mode, heal, feed.
  - Teleport to a player or to coordinates.
  - Give an item (id with common-item suggestions, count), give XP, apply an effect
    (picker, duration, strength).
  - Clear inventory (confirm).
  - Kick, ban, ban-IP.
- **Everyone:** heal all, feed all, game mode all, teleport all to a player, clear
  everyone's effects.
- Names go through `isValidPlayerName`, and actions are version-gated through
  `minVersion`.

### U22 · Toybox: Messages + Timers & schedules `[F1]`

- **Messages**
  - Broadcast, title / subtitle / action bar to everyone, with a color.
  - Recurring announcements: text, every N min, an optional "only when players are
    online".
- **Countdown timers:** name, duration, display (boss bar, action bar, or chat at
  milestones). The end action is a message, a graceful restart with player warnings, a
  backup, or a custom command.
- **Schedules:** at a time of day or every N hours, run an action (e.g. "restart daily at
  04:00 with a 5 min warning").
- **Backend:** `support/toybox_scheduler.rs`, driven by the supervisor like
  `auto_backup`.
  - It reads `.mserve-toybox.json` and sends commands through the shared command path.
  - Schedules persist; a running countdown ends when the server stops.
  - New event `toybox-timer-state` (active countdowns, remaining time) gets added to the
    CLAUDE.md event list.

### U23 · Toybox: Fun + Custom buttons `[F1]`

- **Fun** (version-gated command syntax, e.g. firework item components on 1.20.5+):
  - Fireworks at everyone, lightning storm, random teleport (`spreadplayers`).
  - Mob drop (pick from a curated mob list), a short launch.
  - **Random event every N min**, chosen from the enabled fun events and run by the U22
    scheduler.
- **Custom buttons:** name + color, one or more commands run in order.
  - Target: none, a chosen player (`{player}`), or each online player.
  - An optional confirm. The buttons are pinnable to the Overview like any action.
  - Stored in `.mserve-toybox.json`.

---

## Coverage

| Item | Unit | Item | Unit |
| --- | --- | --- | --- |
| A1 version jar reuse | U5 | C5 MOTD editor fixes | U11 |
| A2 Java labels | U6 | C6 sleep fields unlocked | U13 |
| A3 RAM soft cap | U7 | C7 sleep MOTD + icon | U13 |
| A4 clickable cards | U4 | C8 Telemetry & RCON, Java & Provider | U10 |
| A5 connect slide | U8 | C9 Network page | U10 |
| B1 Details collapse | U4 | C10 plain motd in config editors | U12 |
| B2 RCON spam | U1 | C11 player tables | U14 |
| B3 Toybox - World + link | U19 | D1 RAM over 100% | U2 |
| B4 whitelist prompt | U17 | D2 Percent/Value on chart | U2 |
| B5 pins + Ban-IP | U17, U19 | D3 tab order | U4 |
| C1 status transitions | U9 | D4 filter dropdown | U3 |
| C2 pending settings | U15a, U15b | D5 export folder | U16 |
| C3 remove Server icon row | U12 | D6 backups box border | U4 |
| C4 proxy MOTD in Server list | U12 | E1 proxy Network tab | U18 |
| G1 sleep wake UX | U24, U25 | F1 Toybox | U19–U23 |
