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
- Pre-release: `vMAJOR.MINOR.PATCH-N` (e.g. `v3.8.0-1`). `N` must be a plain number
  up to 65535: the Windows MSI bundler rejects `-pre.1` or `-beta`.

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

## 3. Write the release notes

[CHANGELOG.md](../../../CHANGELOG.md) needs a `## X.Y.Z` section for the version
(a pre-release `X.Y.Z-N` uses the `X.Y.Z` section), with bullets under `### New`,
`### Improved` and `### Fixed`; leave out empty groups. Write what a server owner
notices, in plain words, with no PR numbers or internal terms. Check the lines
against `git log <last tag>..origin/main`. The section is the GitHub release body,
the notes in `latest.json`, and what installed apps show after updating, so it
can't be fixed for people who already have the build. Check it with:

```bash
node scripts/release/release-notes.mjs vX.Y.Z notes.md   # then delete notes.md
```

Then bring the third-party license list up to date (Settings shows it), and commit it
if it changed:

```bash
npm ci && node scripts/third-party-licenses.mjs
```

## 4. Build

```bash
npm install
npm run release:build
```

Signing needs `TAURI_SIGNING_PRIVATE_KEY` + `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
in the environment (locally provided via the project's signing setup; in CI via
GitHub secrets). Output on Windows: NSIS `.exe` + MSI `.msi`; on Linux:
`.AppImage` + `.deb` + `.rpm` — updater artifacts (`.exe`/`.AppImage`) each get
a `.sig`.

## 5. Publish (CI does the heavy lifting)

`.github/workflows/release-tauri.yml` triggers on a pushed `v*` tag. It checks the
versions and the changelog section, creates the release as a **draft**, builds on
`windows-latest` **and** `ubuntu-22.04`, uploads every installer with its `.sig` (the job signs `.deb`/`.rpm` itself if the bundler
didn't), merges the per-installer updater entries into `latest.json`
(`scripts/release/latest-json.mjs` fails if a key such as `windows-x86_64-msi` or
`linux-x86_64-deb` is missing), verifies every signature against the public key in
`tauri.conf.json` with `minisign`, and only then publishes the release as latest.
A failed run leaves a draft, and installed apps keep updating from the previous
release. Never publish a draft by hand, and don't upload assets by hand. A published
release is never rebuilt (the workflow refuses): release a new version instead.

A pre-release is published as a GitHub pre-release, so no installed app is offered it.
Testers install it by hand from the Releases page; the final version then updates them.
A Linux `.rpm` tester may have to use `rpm -U --oldpackage`, because rpm reads
`3.8.0-1` as newer than `3.8.0`.

Never create a repository named `mserve3` again. mserve 3.7.0 and older check
`thetimblank/mserve3` for updates and reach this repository only through GitHub's
rename redirect.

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
- [ ] CHANGELOG.md has the version's section
- [ ] `npm run release:build` succeeds locally (or rely on CI)
- [ ] Tag `vX.Y.Z` matches the bumped version
- [ ] After CI: the release is published (not a draft) and its last job, "Check what installed apps will see", passed
