---
name: release
description: Cut an mserve release — bump the version in all three required files to one semver and build signed installers. Use when the user says "cut a release", "bump the version", "ship a new version", or "build a release".
---

# Release mserve

mserve ships as a signed Tauri desktop app with OTA updates. The updater reads
`latest.json`, whose version comes from `tauri.conf.json` — so the **single most
important rule** is that the version is identical across three files.

## 1. Decide the version

Format:
- Stable: `vMAJOR.MINOR.PATCH` (e.g. `v3.5.0`)
- Pre-release: `vMAJOR.MINOR.PATCH-pre.N` (e.g. `v3.5.0-pre.3`). Cargo and Tauri
  only accept valid semver, so `3.5.0pre3` (no hyphen) fails to build.

Ask the user which, or infer from the latest git tag (`git tag --sort=-v:refname`
/ `git log --oneline -5`).

## 2. Bump the version in ALL THREE files (same value)

- [package.json](../../../package.json) → `"version"`
- [src-tauri/Cargo.toml](../../../src-tauri/Cargo.toml) → `version` under `[package]`
- [src-tauri/tauri.conf.json](../../../src-tauri/tauri.conf.json) → `"version"`

> If the three files currently disagree with each other or with the latest tag,
> point that out before bumping. The release workflow's first step fails the build
> when the pushed tag doesn't match all three.

After editing, **verify all three match**:

```bash
grep -H '"version"' package.json src-tauri/tauri.conf.json
grep '^version' src-tauri/Cargo.toml
```

## 3. Build

```bash
npm install
npm run release:build
```

Signing needs `TAURI_SIGNING_PRIVATE_KEY` + `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
in the environment (locally provided via the project's signing setup; in CI via
GitHub secrets). Output on Windows: NSIS `.exe` + MSI `.msi`; on Linux:
`.AppImage` + `.deb` + `.rpm` — updater artifacts (`.exe`/`.AppImage`) each get
a `.sig`.

## 4. Publish (CI does the heavy lifting)

`.github/workflows/release-tauri.yml` triggers on a pushed `v*` tag. It creates the
release as a **draft**, builds on `windows-latest` **and** `ubuntu-22.04`, uploads
every installer with its `.sig` (the job signs `.deb`/`.rpm` itself if the bundler
didn't), merges the per-installer updater entries into `latest.json`
(`scripts/release/latest-json.mjs` fails if a key such as `windows-x86_64-msi` or
`linux-x86_64-deb` is missing), verifies every signature against the public key in
`tauri.conf.json` with `minisign`, and only then publishes the release as latest.
A failed run leaves a draft, and installed apps keep updating from the previous
release. Never publish a draft by hand, and don't upload assets by hand.

So the normal flow is:

```bash
git commit -am "vX.Y.Z ..."      # only if the user asked to commit
git tag vX.Y.Z
git push && git push --tags
```

**Do not commit, tag, or push unless the user explicitly asks.** Confirm the tag
name matches the version you bumped.

## Checklist
- [ ] Same semver in package.json, Cargo.toml, tauri.conf.json
- [ ] `npm run release:build` succeeds locally (or rely on CI)
- [ ] Tag `vX.Y.Z` matches the bumped version
- [ ] After CI: the release is published (not a draft) and its last job, "Check what installed apps will see", passed
