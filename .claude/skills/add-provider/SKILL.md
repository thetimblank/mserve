---
name: add-provider
description: Add or extend support for a Minecraft server provider (Paper, Velocity, Vanilla, Folia, Spigot, modded, …) — jar resolution, capabilities, telemetry, and config normalization. Use when the user wants to "support a new provider", "add Folia/Spigot/modded", or change how a provider's jars/capabilities work.
---

# Add / extend a server provider

A "provider" is the server flavor (Paper, Velocity, Vanilla…). Support spans the
Rust backend (where jars come from, what telemetry works) and the frontend (which
tabs/capabilities show). Touch each layer that applies.

## Concepts to know first

- Each server records its provider in `mserve.json` as `MserveProvider`
  (`name`, `file`, `download_url?`, `provider_version`, `minecraft_version`,
  `jdk_versions`, `supported_telemetry`, `stable`) — defined in
  [src-tauri/src/app/config_types.rs](../../../src-tauri/src/app/config_types.rs).
- Providers fall into a **`kind`** on the frontend (`plugin` | `vanilla` | proxy)
  that drives capabilities — see `resolvedCatalog.kind` usage in
  [src/lib/server-provider-capabilities.ts](../../../src/lib/server-provider-capabilities.ts).
- Proxies (Velocity/Bungee) have **no RCON and no worlds/plugins-as-jars** the way
  game servers do — telemetry is Server-List-Ping only.

## 1. Jar resolution (backend)

[src-tauri/src/app/commands/providers.rs](../../../src-tauri/src/app/commands/providers.rs)
resolves and downloads jars. Paper-family projects come from the Fill API
(`providers/fill.rs`: `fill_list_entries` / `resolve_fill`); Vanilla has its own
`resolve_*_vanilla` path with a cached manifest in `providers/vanilla.rs`. Each source
has its own file in `commands/providers/`. To add a provider:
- Add its listing + resolution path (reuse `fetch_cached` in `providers/http_cache.rs` for HTTP + disk cache
  with TTL and stale-offline fallback).
- Return entries with the correct `minecraft_version` (note Velocity's version
  handling differs — see the `project == "velocity"` branches).

## 2. Config normalization (backend)

[src-tauri/src/app/support/mserve_config/provider.rs](../../../src-tauri/src/app/support/mserve_config/provider.rs)
infers/normalizes the provider (including from a jar filename) and sets defaults.
Add inference + sensible `jdk_versions` / `supported_telemetry` / `stable` defaults
for the new provider here.

## 3. Telemetry support (backend)

If the provider supports a TPS command, account for it in
[src-tauri/src/app/support/telemetry/tps.rs](../../../src-tauri/src/app/support/telemetry/tps.rs)
(`TpsCommandState`: Paper `/tps`, TickQuery `/tickquery`, else Unsupported).
Proxies should be flagged so the supervisor uses SLP-only and skips RCON.

## 4. Capabilities & UI (frontend)

Add a descriptor to `PROVIDER_DESCRIPTORS` in
[src/lib/server-provider.ts](../../../src/lib/server-provider.ts): its `kind` and
`tab` (which tabs and config files appear), the `supports_*_command` flags,
`default_jdk_versions`, `selectable` (offered in the wizard), and `aliases`.
The aliases drive jar-name inference in
[src/lib/server-provider-capabilities.ts](../../../src/lib/server-provider-capabilities.ts),
which derives the capability flags from the descriptor. Inference checks vanilla
last, like the backend's `normalize_provider_name`, so keep the two in sync.
Verify the creation wizard (`src/pages/create-server/`) offers the provider.
Networks are Velocity-only (`isVelocityProxy` in `lib/network-diagnostics.ts`),
so a new proxy won't be offered as a network proxy until the engine supports it.

## Verify
- Resolve + download a jar for the new provider through the create flow.
- `cargo check` + `npm run build` pass.
- Start a server of that provider and confirm telemetry/tabs behave (see
  **run-debug**). Cross-check against the README "Supported Providers" list and
  update it if the user wants.
