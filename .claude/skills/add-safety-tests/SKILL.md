---
name: add-safety-tests
description: Add characterization tests that pin down what a module does today, so it can be refactored or fixed safely. Tests current behaviour, does not change source code.
disable-model-invocation: true
argument-hint: "[file or folder to cover]"
---

# Add safety tests

Target: $ARGUMENTS

Goal: a safety net, so that later changes to this code cannot silently change its behaviour. These are characterization tests: they record what the code does now, not what it should do.

## Rules

- Do not change source code in this skill. Only add test files (and test fixtures or helpers).
- If the code cannot be tested without changing it (hard-coded globals, network or disk calls with no seam), do not refactor it. List those spots in your report with the smallest change that would make them testable.
- If the current behaviour looks like a bug, still pin it down, name the test `..._current_behaviour_possible_bug`, and add an entry to `docs/quality/BUGS.md`.

## Steps

1. Read the target and list its public functions or entry points and the inputs that matter: normal cases, empty and boundary values, invalid input, and error paths.
2. Follow the project's existing test style, folder layout and framework (see `CLAUDE.md`). If the project has no test setup, propose the standard one for its language and stop to ask before adding it.
3. Write the tests. Prefer real inputs and outputs over mocks; mock only network, clock and randomness.
4. Run them. They must all pass against the current code. Run them a second time to make sure none are flaky.
5. If a coverage tool is set up, report coverage of the target before and after.
6. Commit on the current branch as `test: characterization tests for <target>`.
7. Report: what is now covered, what is not, and the spots that need a seam before they can be tested.
