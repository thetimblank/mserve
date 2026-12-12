---
name: fix-bug
description: Fix one bug the disciplined way - reproduce it with a failing test first, make the smallest fix, run all checks, show the evidence, and update docs/quality/BUGS.md. Use with a BUGS.md id or a bug description.
disable-model-invocation: true
argument-hint: "[BUG-id from docs/quality/BUGS.md, or a description of the bug]"
---

# Fix a bug

Bug to fix: $ARGUMENTS

If that is an id like `BUG-012`, read its entry in `docs/quality/BUGS.md`.

## Rules

- One bug per branch and per PR. If you find another bug on the way, add it to `BUGS.md` as a new entry instead of fixing it here.
- Change only what the fix needs. No drive-by refactors, renames or reformatting of untouched code.
- Do not weaken, skip or delete an existing test to make the suite pass. If an existing test encodes the wrong behaviour, stop and explain before changing it.

## Steps

1. **Branch.** If you are on the default branch, create `fix/<bug-id-or-short-name>`.
2. **Understand.** Read the code path and say in 2–3 sentences what the root cause is. If the cause is not where `BUGS.md` says, say so.
3. **Reproduce first.** Write a test that fails because of the bug. Run it and show that it fails, with the output. If the bug cannot be reproduced, stop and report what you tried; mark it `cannot-reproduce` in `BUGS.md`.
4. **Fix** with the smallest change that addresses the root cause, not the symptom.
5. **Verify.** Run the new test (now passing), then the full test suite, linter, type checker and build from `CLAUDE.md`. Show the commands and a summary of their output. Fix anything you broke.
6. **Update `BUGS.md`**: set `Status: fixed in <branch>` and name the test that covers it.
7. **Commit** with a message like `fix: <what> (BUG-012)` that explains the cause in one or two lines.
8. **Report**: root cause, the change, the test, and the check results. Mention any risk or follow-up.
