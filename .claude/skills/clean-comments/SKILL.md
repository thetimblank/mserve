---
name: clean-comments
description: Remove low-value comments (ones that restate the code, banners, stale or wrong comments, commented-out code) from a file or folder while keeping comments that explain why. Comment-only changes; code behaviour must not change.
disable-model-invocation: true
argument-hint: "[file or folder]"
---

# Clean comments

Target: $ARGUMENTS

## Keep

- Comments that explain **why**: a decision, a constraint, a workaround and what it works around, a link to an issue or spec.
- Warnings a careful reader could not see from the code ("must be called before X", "not thread-safe").
- Public API doc comments (docstrings, JSDoc, XML docs) that describe the contract. Shorten them if they only repeat the signature.
- License headers and tool directives (lint disables, type ignores, pragmas).

## Remove

- Comments that say what the next line plainly does (`// increment i`, `# save the file`).
- Section banners and decorative separators.
- Commented-out code (git history keeps it).
- Notes addressed to a chat or an AI ("as discussed", "Claude added this").

## Fix, don't delete

- A comment that is **wrong** about what the code does. Check the code, then either correct the comment or, if the code looks wrong instead, leave both as they are and add a `docs/quality/BUGS.md` entry.
- `TODO`/`FIXME` items: keep the ones that are still true; delete the ones the code has already resolved.

## Steps

1. Change comments only. Do not touch code, even whitespace in code lines.
2. After editing, run the test suite and the linter to confirm nothing changed.
3. Show `git diff --stat` and a few representative before/after examples.
4. Commit as `chore: remove low-value comments in <target>`.
