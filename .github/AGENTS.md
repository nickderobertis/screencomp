# AGENTS — .github

- Linux/Windows CI runs on PRs and main pushes. The Mac proof runs only for
  PRs requiring it under `macos-policy.mjs`; `macos-context` always reports
  `check (macos-latest)` from explicit prerequisite outcomes, identifying an
  authorized omission without claiming Mac tests ran. Protected names stay fixed.
- `.github/package.json` + `.github/bun.lock` are a private tooling package,
  separate from the root workspace. `github-workflows:test` records ignored
  telemetry without caching; budgets reject it after policy/graph sources change.
- `budget-results.mjs` lists every budgets file with the report its job uploads, or
  why CI does not measure it; `graph.test.mjs` compares that with the tree, so a new
  budget or budgets file needs its entry there. Only Linux uploads: a budget's
  history follows one system. Never make `budget-results` a required check, and keep
  main's in its own workflow, because the next push cancels `ci.yml`'s run.
- Pin actions to a stable major or a commit SHA. Default `permissions` to
  `contents: read`; grant a write scope only on the job that needs it (the binary
  upload job gets `contents: write`, the image push job `packages: write`).
- The visual-docs concurrency group (`visual-docs-${{ github.ref }}`, in the
  reusable workflow and both `examples/visual-docs*.yml`) must keep
  `cancel-in-progress` scoped to PRs (`github.event_name == 'pull_request'`), never
  a bare `true`. The default branch's key (`refs/heads/main`) is shared by every
  push and the scheduled prune, so blanket cancellation lets a follow-up push (a
  quick second merge, the sync bot) kill an in-flight canonical gallery deploy ~2s
  in — a half-deployed gallery someone then re-runs by hand. PR previews still
  cancel (supersede stale ones); push/schedule queue on the shared ref.
- The release workflow runs tests before building any artifact and never
  publishes untested binaries or images. crates.io publish stays gated behind a
  repo variable and a token secret.
- Downloads in workflows and recipes go through `scripts/download.sh`, and
  cargo-binstall through `scripts/binstall.sh`; never a bare `curl`. Upstream's
  installer scripts are not run: `scripts/install-cargo-binstall.sh` and
  `scripts/install-rustup.sh` fetch their binaries through download.sh.
  `action.yml` keeps its own copy of the policy for consumers, and
  `scripts/install.sh` stays standalone, using download.sh only when
  `SCREENCOMP_INSTALL_DOWNLOADER` names it.
- Provision the toolchain with `rustup show` so `rust-toolchain.toml` stays the
  single source of truth.
- The reusable action, Dockerfile, and example workflow are part of the gate:
  CI lints them (actionlint/hadolint), runs the action against its own checkout,
  and builds the image. Keep `action.yml` asset names in lockstep with the
  release workflow's `archive` pattern.
- The downstream half lives in composable actions, not inline workflow steps:
  `action.yml` (install), `visual-docs/action.yml` (gate/gallery/Pages/comment),
  `visual-docs-pages/action.yml` (the run-wide coalesced Pages deploy),
  `gh-pages-maintenance/action.yml` (cleanup/prune). The reusable workflow is thin
  glue that `uses:` them, and a hand-rolled caller composes the SAME actions
  (`examples/visual-docs-custom.yml`), so the two paths can't diverge. Because
  `uses:` can't interpolate a ref, the reusable workflow (and the examples)
  reference these actions via the floating major tag `@v0`; `release.yml`'s
  `advance-major-tag` job force-moves `v0` to each release, so `@v0` always
  resolves to the latest 0.x (and a brand-new action becomes referenceable the
  moment it ships). `reusable_workflow_floats_its_own_action_pins` guards against a
  regression to exact pins.
- The gh-pages cleanup/prune logic is `scripts/visual-docs-gh-pages.sh` — the one
  source of truth. The `gh-pages-maintenance` action runs it via
  `$GITHUB_ACTION_PATH` (the script ships beside the action), so the shipped and
  tested logic cannot diverge. The script is shellcheck-linted in CI since
  actionlint only covers shell embedded in workflows.
- `test-visual-docs.yml` is the PR-time observability for the CLI's
  consumer-facing output contract (classify/comment/gallery/manifest) — the real
  browser capture (`verify-demo`) only runs post-release, too late to block a
  shipped regression. So it triggers on `src/**` + the Cargo manifests (not just
  the workflow/action files), and its `action-smoke` job builds the CLI from the
  PR (`method: source`) and drives the composite action through BOTH an unchanged
  and a drifted capture. Two non-obvious invariants keep it honest: the seeded
  baseline must be `.json` (the format the action looks for — the obsolete
  `.sha256` makes `has_baseline` false and silently skips classify while still
  going green), and the drift step must keep exercising the changed-shot branch
  (classify exit 3 + the gate/comment render), which the unchanged path never
  touches.
- `test-gh-pages-maintenance.yml` exercises that script against a *disposable*
  branch on `screencomp-demo` (never its real gh-pages) via the
  `SCREENCOMP_DEMO_PAT` secret (a token with `contents: write` on the demo repo;
  the default `GITHUB_TOKEN` cannot push cross-repo). It runs on PRs that touch
  the script or the reusable/maintenance workflows (plus manual and weekly), and
  no-ops without the secret, so it never blocks forks or unconfigured clones —
  fork PRs get no secret and skip. Use plain `pull_request`, never
  `pull_request_target`, so untrusted fork code never runs with the secret. A
  single static concurrency group (`test-gh-pages-maintenance`, not keyed by ref,
  `cancel-in-progress: false`) serializes every run so two never mutate the shared
  demo repo at once and an in-flight run always finishes its branch cleanup.
- `screencomp-pages-e2e` is where the COALESCED Pages deploy is tested; nothing
  here can test it (a composite action, the report->deploy artifact hand-off, the
  peaceiris push, and a real Pages build only exist on GitHub). That fixture holds
  its own driver workflow; `scenario.txt` picks the proof (`multi`,
  `single-direct`, `single-coalesced`, `errored`) and `screencomp-ref.txt` names
  the screencomp ref, so a push to its `main` runs one scenario. It pins the
  actions to that ref, not `@v0`: a brand-new action does not exist under `@v0`
  until it ships, so coalescing changes CANNOT be self-tested from this repo
  before release. `single-direct` vs `single-coalesced` upload published-tree
  digests; diffing them is the single-project no-op proof, and `single-direct`
  additionally asserts, inside the lane, that its own Pages build had settled
  before the action returned. Re-run it whenever the coalescing, the artifact
  staging, or the build gate changes. Keep the repository public and undeleted:
  it is the only live proof of any of this, and the galleries must be
  anonymously fetchable.
- The external `pages-repository` + PAT path is NOT proven live and cannot be
  from here: it needs a second repository plus a token with `contents: write` on
  it, and the only such token available (`SCREENCOMP_DEMO_PAT`) points at a real
  consumer whose `gh-pages` must not be written by a test.
  `nickderobertis/nick-derobertis-site` is the real user of it. What IS covered:
  the gate's shell is identical whichever host it runs against (only `REPO` and
  `GH_TOKEN` differ, both contract-asserted), and `pages-token` is validated at
  the boundary. Residual risk: the `git ls-remote` the gate uses to tell a real
  deploy from a no-op runs against the external repository, so a token that
  cannot read its refs fails the lane one step earlier than it would otherwise
  have failed — such a token could not have pushed the gallery either, which
  bounds the exposure to the error message. A token that can push but cannot read
  the Pages API degrades to a `::warning::` and passes, exactly as on the
  same-repository path.
- Sizing anything that waits on a FAILING Pages build: GitHub holds it in
  `building` for 13-27 minutes (measured), against ~20-30s for a healthy one. A
  superseded build is the exception and reports in seconds.
- There are TWO ways a gallery reaches `gh-pages` — `visual-docs`'s direct
  per-lane deploy (`pages-artifact` empty) and `visual-docs-pages`'s coalesced
  one. Both must be gated on the Pages build they trigger, via the SAME three
  steps driving `scripts/visual-docs-pages-build.sh`, or the defect the gate
  exists for stays reachable on the ungated one.
  `pages_build_gate_is_identical_on_both_deploy_paths` holds the two copies
  byte-identical, so edit them together. The direct path reads `gh-pages` because
  its deploy steps leave peaceiris's `publish_branch` at the default — do not
  introduce an input that could configure the deploy and the gate out of step.
- **Release-gated, because `uses:` cannot interpolate a ref.** The reusable
  workflow and the `init` scaffold reach these actions through the floating `@v0`
  tag, which only advances at release, so a change to a composite action is not
  exercised on its real consumers until it ships. The `screencomp-pages-e2e`
  fixture covers what it can pre-release by pinning the branch, but two things
  cannot be: the reusable workflow's own `@v0` wiring, and `screencomp-demo`
  (whose caller is `@v0`). After releasing a change to `visual-docs/action.yml`,
  `visual-docs-pages/action.yml`, or `scripts/visual-docs-pages-build.sh`, run:
  (1) `gh api repos/nickderobertis/screencomp-demo/pages/builds/latest --jq
  .status` after the release's `sync-demo` run, expecting `built`; and (2) check
  that demo run's `report`/`deploy-pages` job logs contain `pages build
  succeeded`. A `::warning::` about `pages:read` there means the consumer's caller
  predates the scaffold that grants it.
- `screencomp-demo`'s entire source is managed HERE, in the `demo/` subdir (the
  source of truth): its static pages, the Playwright config + spec that capture
  them, `screencomp.toml`, and the caller workflow under `demo/.github/`. A CLI
  interface change OR a demo-capture break is fixed by editing `demo/`;
  `sync-demo.yml` then `rsync --delete` mirrors `demo/` directly onto
  `screencomp-demo`'s `main` (no PR — a fully automated loop), preserving the
  demo's `.git`, its committed `shots/baseline/<arch>.json`, and `.githooks/` (the
  hook is installed from the shared `examples/pre-push`); this internal
  `demo/README.md` is not pushed. The demo's capture is one script,
  `demo/capture.sh`, shared by the caller workflow's `capture-command` and the
  reseed below so they can't diverge. When a screencomp release changes the
  capture index's format and leaves that baseline unreadable, `sync-demo` (which
  also runs `on: release: published`, when the demo's `@v0` CLI is the just-released
  one) reseeds `shots/baseline/<arch>.json` from a fresh capture in the SAME pinned
  Playwright container — the byte-reproducibility the whole project rests on — and
  commits it in the same push, so the demo self-heals from seed-not-gate back to
  gating with no human step. A baseline that merely *drifted* (still readable) is
  left alone — that stays the developer's to own. It
  uses the `SCREENCOMP_DEMO_PAT` (`contents: write`; the demo's `main` must allow
  the bot's push), no-ops without the secret, and shares a static `sync-demo`
  concurrency group. Keep `demo/` deterministic and in lockstep with the CLI — a
  stale or non-deterministic managed file ships a broken consumer (an e2e guard,
  `demo_managed_config_is_valid_under_current_schema`, checks `demo/screencomp.toml`
  parses under the live schema). The push triggers the demo's `Visual docs` run on
  the just-synced workflow definition, and the `verify-demo` job waits for that
  exact commit's run, mirrors its pass/fail back into this repo's Actions, and on
  failure dumps the demo's failing logs here — so whether the consumer actually
  works is fully visible from screencomp's CI. `sync-demo` also runs
  `on: release: published`, and a release can change how the CLI *renders* the
  gallery/comment with no `demo/` or baseline change — so when there is nothing to
  commit, the sync step pushes an *empty* commit on a `release`/`workflow_dispatch`
  to force the demo's `Visual docs` to re-run and regenerate its deployed gallery
  against the just-released `@v0` (the demo's only canonical-gallery trigger is
  `push: main`). This is what keeps the deployed demo gallery auto-updating to the
  latest screencomp state, not just to managed-file changes. On `release` this
  workflow RACES `release.yml`: it fires on `release: published` but the assets
  `install.sh` pulls are uploaded a minute or two later, so `scripts/sync-demo-install.sh`
  polls the release's asset list before installing and is non-fatal (the reseed skips without the CLI) — never
  let it `set -e`-abort before the refresh push, or the demo silently never
  updates on release.
