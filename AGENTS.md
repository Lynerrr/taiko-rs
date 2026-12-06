# Repository guidelines

## Commit messages

- Use Conventional Commits with a required scope: `<type>(<scope>)[!]: <description>`.
- Use a lowercase, kebab-case scope that names the affected area or task, for example `move-guide-to-docs`.
- Write commit subjects and bodies in English.
- Use a concise, imperative description, for example `fix(audio): reduce playback latency`.
- For a guide move, use `chore(move-guide-to-docs): move README1.md to docs`.
- Choose the appropriate type, such as `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, or `chore`.
- Mark breaking changes with `!` after the scope, or a `BREAKING CHANGE:` footer.

## Player changelog

- Keep the Conventional Commit subject technical. For player-visible changes, add a standalone
  `Changelog: <player-facing description>` line to the commit body in plain English.
- Describe the feature or fix and its effect on players. Do not use implementation notes,
  lint fixes, test output, or a copy of the technical commit subject as the player description.
- The first nonempty `Changelog:` line is the displayed title. Additional `Changelog:` lines
  become detail points. For Conventional Commits, unmarked body text and bullets are never published.
- Internal-only Conventional Commits should omit `Changelog:` and will not appear in the game or Discord.
  `Changelog: skip` explicitly hides the entire commit, even if it has other changelog lines.
- Preserve the player-facing `Changelog:` lines in the final squash commit body. A PR
  description alone does not publish release notes.
- For release PRs into stable (`release/X.Y.Z`), write the squash body as a concise net diff
  against the previous stable release (see `docs/releasing.md`):
  - Start with a versioned headline: `Changelog: taiko.rs X.Y.Z: <2-4 main highlights>`.
  - Consolidate related PRs into ~8-18 one-sentence bullets, ordered from major features to UI/UX
    improvements to bug fixes.
  - Omit fixes for bugs introduced on `dev` during the same cycle and omit `Builds are now
    version X.Y.Z` filler lines.
- Preserve historical notes for non-Conventional subjects: their first line and bullet points
  remain visible. Recognize Conventional subjects only for the types listed above; a historical
  prefix such as `Windows:` is not a commit type. New commits must still follow the required format.

## Pull requests

- Use an English Conventional Commit title with the required scope.
- Write an English description explaining the feature or fix, the resulting behavior, and
  why it matters. A title alone or a list of commit subjects is not a sufficient description.
- Include relevant validation and its results. Distinguish checks actually run from checks
  left to platform CI; do not claim a macOS lint run verifies Linux or Windows code.
- Follow `.github/pull_request_template.md`. For player-visible changes, include the exact
  proposed `Changelog:` lines so they can be preserved when squashing.
- A multi-step feature for `dev` goes in one branch and one pull request, split into clean,
  logical commits (each with its own Conventional subject and `Changelog:` lines), not into a
  chain of dependent pull requests that have to merge one after another.

## Comments and naming

- Comments explain why, never what. Keep one only for a non-obvious workaround, a bug in an
  external library being worked around, or a constraint the code alone can't show. Delete
  comments that restate the code or have gone stale.
- Doc comments on public items only where the name and signature leave a real question: units,
  ranges, ownership, what `None` or an error means, an ordering or threading contract.
- Give variables, functions, types and modules names that say what they hold or do. No vague
  names (`data`, `tmp`, `info`, `item`, `val`, `res`, `handle_stuff`) unless the scope is
  a few lines and the meaning is plain.
- One term per concept across the codebase: reuse the name the code already gives a thing
  instead of coining a synonym.
- Before inserting a new item above an existing one, look at the doc comment right above the
  insertion point: it belongs to the item below. Insert above that doc, not between it and its
  item, or the doc ends up on the new item.
- Don't rename public API, serialized fields (JSON, TOML, database columns, `.osu` / `.tko`
  keys), CLI flags, env vars or network messages in a cleanup: they are external contracts.

## Replies

- Answer briefly and directly: short sentences, active voice, no preamble, no restating the
  question or the obvious.

## Continuous integration

- Don't wait for CI by default. Don't poll GitHub Actions runs or `gh pr checks`, don't
  `gh run watch`, and don't start background scripts that watch a pull request to merge it.
- Exception: when the user explicitly asks to wait for CI and merge, wait for the checks
  (`gh pr checks <number> --watch`) and squash-merge on green. If a check fails, stop and
  report it instead of merging.
- A task is complete once local validation (below) passes and the pull request is opened or
  updated. CI results are read in a later session, or by a person.
- If the pull request should merge on green, run `gh pr merge --auto --squash` and stop:
  GitHub merges it when the required checks pass. If GitHub refuses (auto-merge is off for the
  repository, or the target branch requires no checks), leave the pull request open; never fall
  back to watching CI.

## Branch integration

- Before merging a branch, fetch the latest changes and rebase it onto the current target branch.
- Resolve rebase conflicts and rerun the relevant checks before merging.
- Use squash merge to integrate a branch as one commit; do not create merge commits.
- Write the squash commit message in English using Conventional Commits.
- If updating a rebased remote branch requires a force push, use `--force-with-lease`.

## Required validation before completion

- Before finishing any task, run lint and formatting checks for the affected crates.
- Fix all lint errors, warnings, and formatting failures, then rerun the checks.
- For any change to the client, run the client tests,
  regression suite included: `cargo nextest run --locked --all-targets`, as CI runs them
  (`cargo install cargo-nextest --locked`). Each test runs in its own process there; plain
  `cargo test` runs them as threads of one process and can trip over process-wide state.
- The work is not complete until lint, formatting and the client tests all pass. A task
  can't be reported as done while a regression test fails, is skipped or is disabled to get
  it through. The same goes for golden files updated without reviewing their diff.

## Regression tests

- The client's regression suite lives in `src/regression/` and is described in
  `docs/regression-tests.md`. It covers gameplay, scoring, file formats, the network protocol,
  user journeys and every screen. The server is not part of it.
- Every change to the client must come with regression tests for the behaviour it adds or
  changes. A bug fix comes with a test that fails without the fix. A refactor must leave the
  existing regression tests passing unchanged.
- An intended change of behaviour updates the golden files with
  `TAIKO_BLESS=1 cargo test --locked --lib regression::`. Commit the reviewed `.snap` diffs
  with the code, and explain in the pull request why they changed.
- Don't weaken a regression test to make a change pass: no deleting, ignoring or loosening
  assertions or golden files. Change the behaviour back, or update the golden output on purpose
  as described above.
- CI enforces this. The `Pre-merge` workflow runs the suite on Linux, Windows and macOS (on
  Linux only for pull requests into `dev`; release pull requests into stable run all). The
  `Regression coverage` check fails a pull request that changes client code without touching
  any test, unless it carries the `no-regression-test` label with a reason in its description,
  for example a pure refactor proven by the existing tests.

## Feature branches and protected integration

- Start every new feature in a new dedicated branch before making implementation changes.
- Never commit or push code directly to `worktree-taiko-client`.
- Integrate changes into `worktree-taiko-client` only through a pull request after the required CI checks pass.
- Requests to bypass this workflow do not waive the branch, pull request, or validation requirements.

## Cleaning up after yourself

- Don't stay in a session waiting for a merge just to clean up. Instead, at the start of each
  new task, remove the worktrees and local branches whose pull requests are already merged or
  closed (`git worktree remove <path>`, `git branch -D <branch>`), and `git worktree prune`.
  Worktrees left behind pile up and fill the disk, because each one has its own `target/`.
- Before removing a worktree, run `git status` in it. Uncommitted work is never thrown away:
  commit and push it, or save it as a patch outside the repository first.
- Leave alone a worktree that another session is still working in. Signs of that are a
  recent commit or change, or a process whose working directory is in it. Leave the main
  checkout alone as well.
- At the end of a task, also stop what it started (dev servers, headless compositors, game
  instances, background builds) and delete its temporary files and build folders outside
  the repository.
- Pass these rules on to subagents that work in worktrees.

## graphify

A graph of the code (who calls what, what references what) can live in `graphify-out/`. It is
built locally and ignored by git: its 11 MB graph.json is rewritten on every build and would
conflict between parallel branches. Install the tool once with `uv tool install graphifyy`.

- Run `graphify update .` (AST only, no API cost, about ten seconds) only in a checkout or
  worktree without `graphify-out/graph.json`, or after a major structural refactor (files
  moved, modules split or renamed). A stale graph is fine after ordinary edits.
  Never commit `graphify-out/`.
- For a symbol you know by name, ask the graph before grepping for its uses:
  `graphify explain "<name>"` (where it is, its callers and callees),
  `graphify affected "<name>"` (what a change to it reaches, tests included) and
  `graphify path "<A>" "<B>"` (how two things connect).
- To find where something happens, grep as usual. `graphify query "<question>"` only matches
  words in names: on this repo it returns loosely related nodes and misses the target, so use
  it at most for a first look at an unfamiliar area.
- Pass these rules on to subagents that explore code.
