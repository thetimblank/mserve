# Testing mserve

mserve uses a **layered test pyramid**: a large, fast base that runs on every change
(CI gate + local pre-push hook) and a small, slow real-server matrix gated to nightly /
pre-release.

| Layer | What | How to run | When |
| --- | --- | --- | --- |
| **L1** | Rust unit tests (parsers, codecs, config, state machine) | `cd src-tauri && cargo test` | every change |
| **L2** | Frontend Vitest (pure logic + heavy hooks, mocked Tauri) | `npm run test:run` | every change |
| **L3** | Fake-Minecraft integration (supervisor → telemetry → store) | `cd src-tauri && cargo test` | every change |
| **L4** | Real-server E2E matrix (real Java + real jars) | `cd src-tauri && cargo test --test e2e -- --ignored` | nightly / pre-release |

## Quick start

```sh
npm install            # also installs the git pre-push hook
npm run test:run       # frontend (L2)
cd src-tauri && cargo test   # backend L1 + L3
```

## Frontend (Vitest)

- Config: [vitest.config.ts](../vitest.config.ts) — jsdom env, `@` alias, global APIs.
- Setup: [src/test/setup.ts](../src/test/setup.ts) mocks `@tauri-apps/api/core`
  (`invoke`) and `@tauri-apps/api/event` (`listen`).
- Test helpers: [src/test/tauri-mock.ts](../src/test/tauri-mock.ts) —
  `mockInvoke(cmd, handler)` to stub an IPC command, `emitTauriEvent(event, payload)`
  to push a backend event to active `listen` subscribers.
- Tests live next to the code: `src/**/*.test.ts(x)`.

```ts
import { mockInvoke, emitTauriEvent } from '@/test/tauri-mock';

mockInvoke('start_server', () => ({ ok: true }));
emitTauriEvent('server-runtime-state', { directory: 'C:/srv', state: 'online' });
```

## Backend (cargo test)

- Unit tests are co-located in `#[cfg(test)] mod tests` next to the code.
- The **fake Minecraft server** (`testkit`) speaks Server-List-Ping + RCON over a
  loopback port so the supervisor/telemetry pipeline can be driven without a JVM.
- Dev-dep: `tempfile` (hermetic temp dirs).

## Real-server matrix (L4)

Behind `--ignored` so it never runs in the fast suite. It downloads real provider jars
(Vanilla / Paper / Velocity, plus a modded jar you supply via `MSERVE_E2E_CUSTOM_JAR`),
boots each with tiny RAM on the JVM from `MSERVE_E2E_JAVA` or `JAVA_HOME` (it doesn't
download Java), asserts `online` + telemetry, then stops. A missing prerequisite skips the
case unless `MSERVE_E2E_REQUIRE=1`. Run it explicitly or via the
`e2e-nightly` workflow.

## CI

- [ci.yml](../.github/workflows/ci.yml) � every PR/push, as parallel jobs gated on
  what changed (docs/`*.md`-only changes run nothing):
  - **Frontend** (`ubuntu-latest`, when anything outside `src-tauri/` changes):
    build + typecheck, Vitest.
  - **Rust tests** (`windows-latest` + `ubuntu-latest`, when `src-tauri/` changes):
    `cargo test`. No Node needed � debug builds don't embed `dist/`.
  - **Rust lint** (same OSes/trigger): `cargo fmt --check` (Linux),
    `cargo clippy --all-targets -- -D warnings`.
  - Rust caches are written only from `main` (PRs restore them) and built without
    debuginfo to keep them small. Editing `ci.yml` itself runs every job.
  - The Rust version is pinned, so a new release's clippy lints can't fail a PR that
    changed nothing. To update it, change `dtolnay/rust-toolchain@<version>` in
    `ci.yml`, `e2e-nightly.yml` and `release-tauri.yml` together, in its own PR.
- [e2e-nightly.yml](../.github/workflows/e2e-nightly.yml) — schedule + manual: the L4
  matrix. Shares the Windows test cache with `ci.yml`, keeping it warm daily.

## Local pre-push hook

`npm install` runs `scripts/install-git-hooks.mjs`, which points `core.hooksPath` at
[.githooks/](../.githooks/). The `pre-push` hook runs the fast suite and blocks the
push on failure, applying the same path rules as CI to the commits being pushed:
`tsc` + Vitest only if the frontend changed (the full `vite build` is left to CI),
`cargo fmt --check` + clippy + `cargo test` only if `src-tauri/` changed. Bypass with
`git push --no-verify`.
