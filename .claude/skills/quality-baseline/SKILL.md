---
name: quality-baseline
description: Measure the repo's current code quality (tests, coverage, lint/type errors, complexity, duplication, smells, known bugs) and append a dated snapshot to docs/quality/QUALITY_LOG.md so before/after can be compared. Read-only for source code.
disable-model-invocation: true
argument-hint: "[optional label, e.g. 'before refactor' or 'week 2']"
---

# Quality baseline

Take a quality snapshot of this repository and record it. Do not change any source code in this skill. The only files you may create or edit are under `docs/quality/`.

Label for this snapshot: $ARGUMENTS (use "snapshot" if empty).

## Steps

1. **Find the commands.** Read `CLAUDE.md` for the test, lint, typecheck and build commands. If one is missing, look at the project files (package.json, pyproject.toml, *.csproj, Cargo.toml, go.mod, Makefile) to find it, and note in the report that `CLAUDE.md` should list it.

2. **Collect each metric.** Run each command and record the number, not an impression. If a tool is not installed or a command fails to run, write `n/a` with the reason. Never estimate a number.

   | Metric | How |
   |---|---|
   | Commit | `git rev-parse --short HEAD` and branch name |
   | Lines of code | `qlty metrics --all --max-depth=1` (or count source files/lines if qlty is missing) |
   | Tests | total / passed / failed / skipped from the test runner |
   | Coverage | line % from the coverage tool, if one is configured |
   | Build | passes or fails |
   | Lint issues | count from the linter (`qlty check --all` if configured, else the project's linter) |
   | Type errors | count from the type checker, if the language has one |
   | Complexity hotspots | `qlty metrics --all --sort complexity --limit 10` — keep the top 10 files with their complexity |
   | Code smells / duplication | `qlty smells --all` — total count, and count of duplication smells |
   | TODO / FIXME / HACK | count with a search across source files |
   | Known open bugs | count of open items in `docs/quality/BUGS.md`, if it exists |

3. **Save the raw output** of the metrics and smells commands to `docs/quality/snapshots/<YYYY-MM-DD>-<short-sha>.txt`.

4. **Append a row** to `docs/quality/QUALITY_LOG.md`. Create the file with this header if it does not exist:

   ```
   | Date | Label | Commit | Tests (pass/total) | Coverage | Lint | Type errs | Smells | Dup smells | Top complexity | TODOs | Open bugs |
   |---|---|---|---|---|---|---|---|---|---|---|---|
   ```

5. **Compare.** If an earlier row exists, show a short table of what changed since the previous snapshot and since the first one, marking each metric as better, worse or same. Note that LOC going down while tests go up is usually good, and that a falling smell count with a falling test count is not.

6. **Report** in under 15 lines: the row you added, the three biggest changes, and the 3 files that most need attention (highest complexity combined with open bugs or missing tests).
