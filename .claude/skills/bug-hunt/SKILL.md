---
name: bug-hunt
description: Read-only audit that hunts for real bugs (logic errors, broken edge cases, error handling, concurrency, resource leaks, security) in a folder or the whole repo, verifies each one, and records ranked findings in docs/quality/BUGS.md. Does not fix anything.
disable-model-invocation: true
argument-hint: "[path or area to audit, empty = whole repo]"
---

# Bug hunt

Audit `$ARGUMENTS` (the whole repository if empty) for real bugs. This is read-only: do not edit source files. The only file you write is `docs/quality/BUGS.md`.

## What counts

Report only things that make the program behave wrongly or unsafely:
logic errors, off-by-one and boundary mistakes, unhandled errors or swallowed exceptions, null/undefined paths, race conditions and shared state, resource leaks (files, sockets, handles, connections), wrong assumptions about input, injection or path traversal, secrets in code, and behaviour that contradicts the docs or tests.

Skip style, naming, formatting, "could be cleaner" and speculative refactors. A reviewer asked to find problems always finds something, so if you are not confident it is a real defect, leave it out.

## Steps

1. **Map the code.** List the main modules and entry points, and read `CLAUDE.md`. Decide how to split the work into 3–6 areas of similar size.
2. **Fan out.** Use one subagent per area. Give each the "What counts" list above and ask for candidates with: file and line, what goes wrong, the input or sequence that triggers it, and how to confirm it.
3. **Verify every candidate yourself** before recording it. Read the code path end to end. Where it is cheap, confirm by running an existing test, a small script, or the app. Drop anything you cannot support with the code. Mark each kept finding as `confirmed` (reproduced) or `likely` (clear from the code but not run).
4. **Rank** by severity: `critical` (data loss, security, crash in a main path), `high` (wrong results in common use), `medium` (edge cases, error paths), `low` (rare and harmless).
5. **Record** in `docs/quality/BUGS.md`. Keep existing entries; give new ones the next id. Do not duplicate a bug already listed. Format:

   ```
   ## BUG-012 [high] [likely] Short title
   - Where: src/path/file.ext:123 (function name)
   - What happens: ...
   - Trigger: ...
   - How to confirm: ...
   - Suggested test: ...
   - Status: open
   ```

6. **Report**: counts by severity, the top 5 to fix first and why, and any area you could not audit properly.
