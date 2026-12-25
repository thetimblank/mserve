# src/CLAUDE.md — React/TypeScript frontend

Frontend-specific guidance. See the root [CLAUDE.md](../CLAUDE.md) for the IPC
contract, event list, and release rule.

## Directory roles

| Path | Role |
| --- | --- |
| `main.tsx` | App root: providers + React Router routes |
| `pages/` | One file per route (`Home`, `Servers`, `Server`, `Settings`, `Network`, `Setup`, `JavaGuide`, `CreateServer`, `Feedback`) |
| `pages/server/` | Server-detail building blocks: `hooks/`, `stats/`, panels, tabs, utils |
| `pages/create-server/` | Multi-slide creation wizard + its own Context |
| `pages/network/` | React Flow canvas (hidden for launch) + multi-server orchestration |
| `components/` | Shared feature components (cards, forms, editors, the runtime monitor) |
| `components/ui/` | shadcn/Radix primitives (button, dialog, select, chart…) — generated style, edit sparingly |
| `data/` | **Global state**: React Context providers (see below) |
| `lib/` | Services, schemas, mappers, pure helpers (no JSX) |
| `hooks/` | Cross-cutting hooks (e.g. `use-mobile`) |

## Talking to the backend

Two primitives from `@tauri-apps/api`:

```ts
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// Call a command. Args are camelCase; the call resolves or throws a string.
await invoke('start_server', { directory, javaExecutable });

// Subscribe to a backend event; returns an unlisten() — call it on cleanup.
const unlisten = await listen('server-runtime-state', (e) => { /* e.payload */ });
```

The fourteen backend → frontend events and where they're consumed:

| Event | Payload (camelCase) | Primary consumer |
| --- | --- | --- |
| `server-runtime-state` | `{ directory, state, pid, startedAt, exitCode, stderrTail, serverPort, stopRequested }` | `components/server-runtime-monitor.tsx`, `pages/server/hooks/use-server-runtime.ts` |
| `server-telemetry` | `{ directory, sample }` | `server-runtime-monitor.tsx`, `use-server-runtime-feeds.ts` |
| `server-output` | `{ directory, stream, line }` (`stream`: `stdout`/`stderr`/`system`) | `server-runtime-monitor.tsx`, `use-server-runtime-feeds.ts` |
| `java-download-progress` | `{ majorVersion, downloadedBytes, totalBytes, progress, done }` | `data/java-download.tsx` |
| `server-jar-download-progress` | `{ downloadId, downloadedBytes, totalBytes, progress, done }` | `pages/create-server/slides/SlideVersion.tsx` |
| `modpack-install-progress` | `{ installId, stage, message, filesDone, filesTotal, progress, done }` | `pages/create-server/use-run-create-server.ts` |
| `playit-claim-state` | `{ status, claimUrl, error }` | `hooks/use-playit-account.ts` |
| `playit-tunnel-state` | `{ directory, status, address, error, message }` | `pages/server/hooks/use-server-tunnel.ts` |
| `server-upnp-state` | `{ directory, status, address, error }` | `pages/server/hooks/use-server-upnp.ts` |
| `app-close-requested` | `{ runningServerDirectories }` | `components/close-warning-dialog.tsx` |
| `app-quit-progress` | `{ forUpdate, stopping, finishing }` (server directories) | `components/close-warning-dialog.tsx` |
| `app-quit-cancelled` | none | `components/close-warning-dialog.tsx` |
| `server-backups-changed` | `{ directory, reason, deletedBackupsCount, error }` | `components/server-runtime-monitor.tsx` (rescans the server's backups) |
| `toybox-timer-state` | `{ directory, countdowns: [{ id, name, timerId, display, color, totalSeconds, remainingSeconds, endsAt }] }` | `pages/server/toybox/use-toybox-schedules.ts` (`useToyboxCountdowns`) |

`state` is the authoritative lifecycle string (`offline|starting|online|stopping|crashed|running-external|sleeping`).

**Claimed-server pattern:** `server-runtime-monitor.tsx` is an app-wide listener
that keeps the home/network views in sync. When the server-detail page mounts it
"claims" that server (see `lib/server-runtime-registry.ts`) so the two don't fight
over optimistic updates. If you add a new place that drives a server, respect the
registry. Both loops recover boot failures (wrong Java, unsupported `--nogui`)
through the shared `lib/server-start-recovery.ts`.

## State (Context, not Redux/Zustand)

Seven providers in `data/` (plus the theme). Three persist to `localStorage`
(through `lib/local-storage.ts`), and networks also persist to disk:

| Provider | File | Storage key |
| --- | --- | --- |
| `ServersProvider` | `data/servers.tsx` | `mserve.servers.v4` |
| `NetworksProvider` | `data/networks.tsx` | `mserve.networks.v1` (disk `networks.json` is source of truth) |
| `UserProvider` | `data/user.tsx` | `mserve.user.v1` |
| `JavaRuntimesProvider` | `data/java-runtimes.tsx` | none (rescanned on startup) |
| `JavaDownloadProvider` | `data/java-download.tsx` | none (transient dialog state) |
| `ServerUpdatesProvider` | `data/server-updates.tsx` | none (jar update checks, re-run each launch) |
| `NetworkSyncProvider` | `data/network-sync.tsx` | none (writes network edits to config files; prunes servers that left mserve, writing config only when the folder was deleted) |
| Theme | `components/theme-provider.tsx` | `vite-ui-theme` (default `dark`) |

> Bumping a persisted schema = bump the key version suffix (`.v4`, `.v1`) so old
> blobs don't deserialize into the new shape.

Heavy per-page logic lives in hooks, not components — notably
`pages/server/hooks/use-server-runtime.ts` (lifecycle and optimistic updates, with the
console/telemetry listeners in `use-server-runtime-feeds.ts` and start/stop/restart in
`use-server-runtime-actions.ts`) and `use-server-terminal.ts` (per-server console history).
Prefer extending these over inlining logic in JSX. Automatic backups aren't
frontend logic: the backend supervisor runs them.

**Networks:** a proxy's Network tab (`pages/server/server-network-tab.tsx` and
`pages/server/network/`) is where its backends are added, removed and ordered. The
record in `networks.json` is the wanted state; `lib/network/plan.ts` compares it with
the files as they will be on the next start and writes only what differs
(`proxy-config.ts`: velocity.toml and BungeeCord's config.yml; `backend-config.ts`:
server.properties, spigot.yml, Paper's configs, and restoring them on removal). Edit a
network through `useNetworkSync().editNetwork`, which saves at once and one write at a
time; while a server runs the backend stages its files. The `/network` canvas is behind
`SERVER_NETWORKS_PAGE_ENABLED` (`lib/features.ts`).

**Toybox:** every action (World panel, player menus, the Toybox tab) is one entry in
the registry `lib/toybox/actions.ts` (sections, inputs, command builder, `minVersion`,
confirm, pinnable), with the World and Game rules entries in `lib/toybox/world-actions.ts`
and the Fun ones in `lib/toybox/fun-actions.ts` (builders in `fun.ts`, 1.13+ syntax).
Game rule values come from `get_gamerules` through `pages/server/toybox/use-toybox-live-state.ts`
(`ToyboxLiveState`: the server version, and the rules the shown actions list in
`gamerules`). An action whose inputs need a form (`isToyboxFormAction`: several inputs, or a
`number` with a `NumberRule` and optional unit, slider or presets, or a `player`) renders
through `pages/server/toybox/toybox-input-form.tsx` and isn't pinnable; values are parsed with
`parseToyboxNumber`. An action on everyone online sets `needsPlayersOnline`, so the tab and the
Overview disable it while no one is. Pins live in `.mserve-toybox.json`, read and saved through
`lib/toybox/toybox-store.ts`; actions run through `pages/server/toybox/use-toybox-runner.tsx`
(a `build` may return several commands, sent in order: a title and its subtitle).
Add an action to the registry rather than a button in a panel. A tab card is the control
itself for on/off rules, a command with a `switchFlag` (Operator) and an action without inputs
(`toybox-action-card.tsx`); give a `description` only when it says more than the label. A card
that is itself an on/off control uses `lib/toggle-surface.ts`, as `ToggleCard` does. A section shows those cards before the ones with inputs (`groupToyboxCards`). The
announcements, countdown timers and schedules (`lib/toybox/schedules.ts`) are saved data in the same sidecar
(`get/set_server_toybox_schedules`), edited in the Messages and Timers & schedules sections
(`editors: true` on the section) through auto-saving drafts (`use-toybox-draft.ts`, fields in
`toybox-schedule-fields.tsx`), and run by the backend scheduler. Their actions are one tagged
union (`ToyboxScheduledAction`): a new kind of scheduled action is a new `type` there and in
`support/toybox/schedules.rs`. Custom buttons (`lib/toybox/custom-buttons.ts`, the
`customButtons` list of the same data, edited in `toybox-custom-buttons-section.tsx`) become
registry-shaped actions through `buildCustomButtonAction` (pin id `custom:<id>`), so they pin
and run like the rest; the Overview passes them to `getPinnedToyboxActions`, and
`ToyboxRunContext.players` carries who is online for a button run for each player. The
scheduler builds random fun events and custom buttons in Rust (`toybox_scheduler/fun.rs`,
`buttons.rs`): both sides are tested against `lib/toybox/toybox-command-vectors.json`, so
change a builder on both sides and add a vector.

Larger features keep their parts next to the main file: a folder named after the
component (`components/motd-editor/`, `components/server-item-list/`) or sibling files
(`pages/server/backup-settings-drawer.tsx`). `data/servers.tsx` holds the provider and
re-exports the `Server` type and status helpers from `server-model.ts` and
`server-status.ts`; `lib/motd-format.ts` and `lib/network-config-engine.ts` re-export
their split-out parts the same way, so keep importing from those.

## Routing (React Router 7)

```
/                          Home (dashboard)
/servers                   all servers
/setup                     initial setup
/java-guide                Java compatibility guide
/network                   network canvas (off: redirects to /servers, see lib/features.ts)
/servers/new               creation wizard
/servers/:serverId/:tab?   server detail (tab optional)
/feedback                  feedback / bug report
/settings                  app settings
```

Server-detail tabs (`overview`, `network`, `settings`, `statistics`, `toybox`, `plugins`,
`mods`, `worlds`, `datapacks`, `backups`) are **gated by provider capability**: modded
servers get Mods instead of Plugins, vanilla gets neither, only a proxy gets Network,
and a proxy hides the Toybox, Worlds, Datapacks and Backups. The gate lives in
`lib/server-provider-capabilities.ts`; tab routing in `pages/server/`.

## Conventions

- **Filenames:** pages `PascalCase.tsx`; everything else `kebab-case.tsx/.ts`.
  Suffix by role: `-types`, `-constants`, `-schema`, `-service`, `-utils`,
  `use-*` for hooks.
- **Function prefixes:** `handle*` (event handlers), `is*` (predicates/guards),
  `map*` (shape converters), `build*` (string/command builders), `resolve*`
  (lookups), `parse*` (input parsing).
- **Styling:** Tailwind utilities + `class-variance-authority` for variants;
  compose classes with `cn()` from `lib/utils.ts`. Don't hand-roll CSS files.
- **Borders:** borders and dividers are 2px (`border-2`, `border-t-2`, `divide-y-2`,
  `h-0.5` separators), also in components freshly added from shadcn.
  `test/border-width.test.ts` fails on a 1px one.
- **Toasts:** user-facing errors go through `sonner` (`toast.error(...)`), not
  `alert`/`console`.
- **Path alias:** `@/` → `src/` (configured in `tsconfig.json` + `vite.config.ts`).
- **CSP:** release builds enforce the policy in `src-tauri/tauri.conf.json`
  (`app.security.csp`). Remote images are allowed only from `cdn.modrinth.com`,
  and the only remote `connect-src` is Sentry; fetch other remote data in Rust.
  A new remote image host needs a CSP entry. `tauri dev` loads Vite directly and
  skips the CSP, so check a CSP change with `npx tauri build --debug --no-bundle`.
- TS is **strict** with `noUnusedLocals`/`noUnusedParameters` — `npm run build`
  fails on unused symbols, so clean them up.

## UI building blocks

Reach for these shared pieces instead of hand-rolling the pattern:

- **Buttons:** there is no `outline` variant; use `secondary`.
- **Single-choice button groups** use `components/ui/segmented-control.tsx`, never
  two buttons swapping `default`/`secondary`.
- **Empty states** use `components/empty-state.tsx`. "Nothing here yet" (`empty`)
  and "search found nothing" (`no-results`) are different variants.
- **Search + filter rows** use `components/filter-bar.tsx`: one row on top, never a
  left filter panel.
- **Durations** (minutes/hours inputs) use `components/duration-picker.tsx`.
- **Settings pages** use `components/settings/settings-layout.tsx` and build each
  section body from `SettingsRows` / `SettingsRow` (label + description left,
  control right; wide inputs as children). No Card or border around a section.
- **Icons:** generic `lucide-react` icons only (no brand logos), so they match each
  other. Avoid the "magic" icons (`Wand2`, `Sparkles`).

## Experience tiers

The user picks **Beginner**, **Standard** or **Advanced** (`experience_level` in
`data/user.tsx`, default `standard`). Gate UI through `useExperience()`
(`isBeginner`, `isAdvanced`, `atLeast(level)`), never the stored field directly.

| Area | Beginner | Standard | Advanced |
| --- | --- | --- | --- |
| RAM | Auto + presets | Auto, presets, slider | Everything |
| Provider pick (wizard) | "What do you want to build?" goal cards | Provider grid with short descriptions + help | Provider grid + manual jar/metadata |
| Java in wizard | Automatic, inline "Download Java N" when missing | Auto or pick a detected runtime | Plus a manual java path |
| Overview | Activity feed instead of console, stats/details hidden by default | Full overview + console | Full |
| Server settings | Name, server list (MOTD/icon), auto restart, backups, sleep, tunnel, security, Java (auto/download only), featured server.properties fields | Adds stats tab, provider & telemetry, all featured config files | Adds custom flags, java path override, YAML editors, all raw properties, location, forwarding secrets / host overrides |

Tunneling stays visible to beginners: it is the easiest way for them to host.
