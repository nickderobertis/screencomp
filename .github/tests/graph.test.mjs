import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync, spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { history, prEvent } from './history.mjs';
import { budgetResultProblems, budgetResults, wiringFiles } from '../budget-results.mjs';
import { evaluate, interpolate, matrices, releaseTargets, resolveEvent, resolveFanout, resolveRun, root, sourceDigest, triggered, validateWorkflow, workflows } from '../workflow-graph.mjs';
const required = ['action', 'action-download', 'check (macos-latest)', 'check (ubuntu-latest)', 'check (windows-latest)', 'llmlint', 'pr-title', 'workflows'];
const classes = JSON.parse(readFileSync(join(root, '.github/event-classes.json'), 'utf8')).classes;
test('actual workflow graph resolves every event/diff/ownership route and records lifecycle telemetry', () => {
  const h = history(); const graph = workflows(); const scenarios = [];
  try {
    for (const klass of classes) for (const kind of Object.keys(h.heads)) for (const fork of [false, true]) for (const publish of [false, true]) for (const branch of ['fix/ordinary', 'release-plz-2026']) {
      const head = h.heads[kind];
      const event = klass.eventName === 'pull_request' ? prEvent({ fork, branch, action: klass.action, base: h.base, head }) : { action: klass.action, ref: klass.ref, before: h.base, repository: { full_name: 'nickderobertis/screencomp' }, release: { tag_name: 'v0.4.10', target_commitish: head }, workflow_run: { name: 'Release', head_sha: head, conclusion: 'success' } };
      const classification = h.classify(event, head, { eventName: klass.eventName });
      const scenario = { id: `${klass.id}/${kind}/${fork ? 'fork' : 'same'}/${publish}/${branch}`, class: klass.id, eventName: klass.eventName, event, head, diff: kind, fork, branch, publish, inputs: { 'macos-diagnostic': klass.diagnostic ?? false }, classification, paths: kind === 'source' ? ['src/lib.rs'] : kind === 'version-only' ? ['Cargo.toml', 'Cargo.lock', 'CHANGELOG.md'] : ['Cargo.toml'] };
      const runs = resolveFanout(scenario, graph);
      for (const run of runs) for (const row of run.rows) if (row.macos) {
        assert.ok((row.workflow === 'ci.yml' && (scenario.eventName === 'pull_request' || klass.diagnostic)) || (row.workflow === 'release.yml' && scenario.eventName === 'release'), `${scenario.id}: forbidden Mac route ${JSON.stringify(row)}`);
      }
      if (klass.eventName === 'pull_request') {
        const names = runs.flatMap(r => r.rows.map(row => row.displayName));
        for (const name of required) assert.equal(names.filter(n => n === name).length, 1, `${scenario.id}: required context ${name}`);
        const mac = runs.find(r => r.workflow === 'ci.yml').rows.find(row => row.job === 'check-macos');
        assert.equal(mac.enabled, classification.macosRequired);
        assert.equal(runs.find(r => r.workflow === 'ci.yml').results['macos-context'].result, 'success');
      }
      if (klass.eventName === 'workflow_dispatch') {
        const mac = runs.find(r => r.workflow === 'ci.yml').rows.find(row => row.job === 'check-macos');
        assert.equal(mac.enabled, klass.diagnostic ?? false);
      }
      scenarios.push({ ...scenario, runs });
    }
    const arches = [...new Set(releaseTargets(graph).map(t => t.startsWith('aarch64') ? 'arm64' : 'x86_64'))];
    for (const arch of arches) for (const publish of [false, true]) {
      const scenario = scenarios.find(s => s.class === 'pr-synchronize' && !s.fork && s.publish === publish);
      const run = resolveRun('visual-docs-reusable.yml', scenario, graph, { arches: JSON.stringify([arch]), publish, pages: publish });
      assert.ok(run.rows.every(row => !row.macos));
      scenarios.push({ id: `reusable/${arch}/${publish}`, class: 'reusable-call', runs: [{ workflow: 'visual-docs-reusable.yml', ...run }] });
    }
    const lifecycles = [];
    for (const prClass of ['pr-opened', 'pr-synchronize', 'pr-reopened']) for (const kind of Object.keys(h.heads)) for (const fork of [false, true]) for (const publish of [false, true]) {
      const select = (klass, diff = kind, owner = fork, branch = 'fix/ordinary') => scenarios.find(s => s.class === klass && s.diff === diff && s.fork === owner && s.publish === publish && s.branch === branch);
      const events = [select(prClass), select('base-push'), select('pr-synchronize', 'version-only', false, 'release-plz-2026'), select('release-pr-merge', 'version-only', false), select('release-tag-push'), select('release-published'), select('downstream-smoke'), select('repository-dispatch')];
      const spendingRuns = events.flatMap(s => s.runs.filter(r => r.rows.some(row => row.macos)).map(r => ({ event: s.class, scenario: s.id, workflow: r.workflow, jobs: r.rows.filter(row => row.macos) })));
      lifecycles.push({ id: `${prClass}/${kind}/${fork}/${publish}`, events: events.map(s => s.id), spendingRuns });
    }
    const jobsPerRun = Math.max(...scenarios.flatMap(s => s.runs.map(r => r.rows.filter(row => row.macos).length)));
    const runsPerChange = Math.max(...lifecycles.map(l => l.spendingRuns.length));
    mkdirSync(join(root, '.github/.telemetry'), { recursive: true });
    const telemetryPath = join(root, '.github/.telemetry/macos-policy.json');
    writeFileSync(telemetryPath, JSON.stringify({ schemaVersion: 1, sourceDigest: sourceDigest(), releaseTargets: releaseTargets(graph), jobsPerRun, runsPerChange, scenarios, lifecycles }, null, 2) + '\n');
    const reportedPath = join(root, '.github/.telemetry/sdk-result.json');
    try {
      for (const [metric, expected] of [['jobs-per-run', jobsPerRun], ['runs-per-change', runsPerChange]]) {
        execFileSync(process.execPath, [join(root, '.github/macos-budget.mjs'), '--metric', metric, '--telemetry', telemetryPath], { env: { ...process.env, ONEBUDGETSPEC_RESULT: reportedPath }, encoding: 'utf8' });
        const reported = JSON.parse(readFileSync(reportedPath, 'utf8'));
        assert.equal(reported.value, expected);
        const detail = JSON.parse(reported.detail);
        assert.deepEqual(detail.releaseTargets, releaseTargets(graph));
        assert.equal(detail.sourceDigest, sourceDigest());
        assert.equal(detail.scenarios.length, scenarios.length);
      }
    } finally { rmSync(reportedPath, { force: true }); }
  } finally { h.clean(); }
});
test('unsupported expressions, runners, reusable calls and missing needs fail explicitly', () => {
  assert.throws(() => evaluate('unknown.context', {}), /Unrecognized named-value/);
  const scenario = { eventName: 'push', event: {}, head: 'exact-head', classification: {}, paths: [] };
  for (const job of [{ 'runs-on': '${{ inputs.unresolved }}' }, { uses: 'other/repo/.github/workflows/a.yml@main' }, { 'runs-on': 'ubuntu-latest', needs: 'missing' }]) assert.throws(() => resolveRun('test.yml', scenario, { 'test.yml': { jobs: { job } } }), /unresolved/);
  assert.deepEqual(matrices({ os: ['linux', 'mac'], arch: ['x64', 'arm'], exclude: [{ os: 'mac', arch: 'arm' }], include: [{ os: 'mac', arch: 'arm', extra: true }] }, {}), [{ os: 'linux', arch: 'x64' }, { os: 'linux', arch: 'arm' }, { os: 'mac', arch: 'x64' }, { os: 'mac', arch: 'arm', extra: true }]);
});
test('release graph preserves every platform/artifact and gates Linux publication on both builders', () => {
  const graph = workflows(); const contract = JSON.parse(readFileSync(join(root, '.github/release-contract.json'), 'utf8'));
  assert.deepEqual(releaseTargets(graph), contract.targets);
  const jobs = graph['release.yml'].jobs;
  assert.deepEqual(jobs.upload.needs, ['build', 'build-darwin']);
  assert.equal(jobs.upload['runs-on'], 'ubuntu-latest');
  for (const id of ['build', 'build-darwin']) {
    assert.equal(jobs[id].needs, 'test');
    assert.equal(jobs[id].steps[0].with.ref, '${{ github.event.release.tag_name }}');
    assert.ok(jobs[id].steps.some(s => s.run?.includes('node scripts/release-artifact.mjs')));
    assert.ok(jobs[id].steps.findIndex(s => s.run?.includes('node scripts/release-artifact.mjs')) < jobs[id].steps.findIndex(s => s.uses === 'actions/upload-artifact@v4'));
    assert.equal(jobs[id].permissions, undefined);
    assert.ok(jobs[id].steps.some(s => s.uses === 'actions/upload-artifact@v4' && s.with['if-no-files-found'] === 'error'));
  }
  assert.equal(jobs['build-darwin']['runs-on'], 'macos-15');
  // Native build, then the production pack command the Linux release test
  // drives, then install-and-run of the packed archive, all before upload.
  const darwinSteps = jobs['build-darwin'].steps.filter(s => s.run && s.run !== 'rustup show');
  const perTarget = command => ['read -r -a targets <<< "$DARWIN_TARGETS"', 'for target in "${targets[@]}"; do', command, 'done'];
  assert.deepEqual(darwinSteps.map(s => [s.name, s.run.trim().split('\n').map(line => line.trim())]), [
    ['Build each target natively', perTarget('just build-release "$target"')],
    ['Pack each compiled binary', perTarget('node scripts/release-artifact.mjs pack "$target" "$TAG"')],
    ['Install and run each packed artifact', perTarget('node scripts/release-artifact.mjs verify-install "$target" "$TAG"')],
  ], 'Darwin release must build, pack and install-verify every declared target, in that order');
  for (const step of darwinSteps.slice(1)) assert.equal(step.env.TAG, '${{ github.event.release.tag_name }}');
  assert.equal(jobs['build-darwin'].steps.at(-1).uses, 'actions/upload-artifact@v4');
  assert.deepEqual(jobs['build-darwin'].env.DARWIN_TARGETS.split(/\s+/), ['aarch64-apple-darwin'], 'macOS releases are Apple Silicon only');
  assert.deepEqual(Object.keys(contract.darwinExecution), ['aarch64-apple-darwin']);
  assert.ok(Object.values(contract.darwinExecution).every(mode => mode === 'native'));
  assert.ok(!releaseTargets(graph).includes('x86_64-apple-darwin'), 'Intel macOS is no longer released');
  // The one Mac job builds natively: no Rosetta provisioning, x86_64
  // execution or extra rustup target for a cross-compiled Darwin build.
  for (const step of jobs['build-darwin'].steps) assert.doesNotMatch(JSON.stringify(step), /rosetta|arch -x86_64|x86_64-apple-darwin|rustup target add/i);
  assert.match(jobs.upload.steps.at(-1).run, /\*\.tar\.gz.*\*\.zip.*\*\.sha256/);
  // Every other lane uses the build mode, which packs, installs and runs in one
  // command on its native runner.
  for (const step of Object.entries(jobs).filter(([id]) => id !== 'build-darwin').flatMap(([, job]) => job.steps ?? [])) assert.doesNotMatch(step.run ?? '', /release-artifact\.mjs\s+(pack|verify-)/);
  for (const id of ['publish-crate', 'advance-major-tag']) assert.deepEqual(jobs[id].needs, ['upload']);
  const helper = readFileSync(join(root, 'scripts/release-artifact.mjs'), 'utf8');
  // Mach-O execution requires a Mac host. The native subprocess journey proves
  // the shared builder/installer and the Linux test drives the Darwin pack
  // step; this structural check covers the architecture declaration and the
  // release job's native commands.
  assert.doesNotMatch(helper, /\/usr\/bin\/arch|Rosetta/);
  assert.match(helper, /binarySha256 !== installedSha256/);
  for (const doc of contract.contents.slice(1)) assert.ok(helper.includes(doc));
});
test('release.yml publishes nothing for any platform until the Mac release job has succeeded', () => {
  const jobs = workflows()['release.yml'].jobs;
  // A publishing job is one that writes outside the run: a release-asset
  // upload, a registry publish, a pushed ref, or a write-scoped token.
  const publishes = job => (job.steps ?? []).some(s => /\bgh release (upload|create|edit)\b|\bcargo publish\b|\bgit push\b|\bdocker push\b/.test(s.run ?? '') || s.with?.push === true)
    || Object.values(job.permissions ?? {}).includes('write');
  const publishing = Object.keys(jobs).filter(id => publishes(jobs[id]));
  assert.deepEqual(publishing.sort(), ['advance-major-tag', 'publish-crate', 'upload'], 'a new publishing job must be listed here and gated on build-darwin');
  assert.ok(!publishes(jobs['build-darwin']), 'the Mac release job itself publishes nothing');
  const needs = id => [jobs[id].needs ?? []].flat();
  // Every job on the path from build-darwin must keep GitHub's default
  // success() gate: always()/failure()/cancelled() would run past a failed Mac job.
  const ancestors = (id, seen = new Set()) => { for (const parent of needs(id)) if (!seen.has(parent)) { seen.add(parent); ancestors(parent, seen); } return seen; };
  for (const id of publishing) {
    const chain = ancestors(id);
    assert.ok(chain.has('build-darwin'), `${id} must transitively need build-darwin`);
    for (const gated of [id, ...chain]) assert.doesNotMatch(String(jobs[gated].if ?? ''), /always\(\)|failure\(\)|cancelled\(\)/, `${gated} must not run after a failed or skipped dependency`);
  }
});

test("fan-out follows actual workflow_run names and keeps the exact artifact head", () => {
  const scenario = { eventName: "push", event: { ref: "refs/heads/main" }, head: "exact-head", classification: { macosRequired: false }, paths: [] };
  const graph = {
    "build.yml": { name: "Builder", on: { push: null }, jobs: { build: { "runs-on": "ubuntu-latest" } } },
    "smoke.yml": { name: "Smoke", on: { workflow_run: { workflows: ["Builder"], types: ["completed"] } }, jobs: { install: { "runs-on": "ubuntu-latest" } } },
  };
  const runs = resolveFanout(scenario, graph);
  assert.deepEqual(runs.map(r => r.workflow), ["build.yml", "smoke.yml"]);
  assert.equal(runs[1].triggeredBy, "build.yml");
  assert.equal(runs[1].rows[0].head, scenario.head);
  graph["build.yml"].on.workflow_run = { workflows: ["Smoke"] };
  assert.throws(() => resolveFanout(scenario, graph), /cycle/);
});

test('workflow parsing rejects unsupported scheduling filters rather than counting zero', () => {
  const workflow = workflows()['ci.yml'];
  for (const on of [{ pull_request: { unknown: ['value'] } }, { push: { tags: 'v*' } }, { made_up_event: null }]) assert.throws(() => validateWorkflow('invalid.yml', { ...workflow, on }), /unsupported/);
  for (const declarations of [null, [], { bad: null }, { bad: { type: 'boolean', default: 'false' } }]) assert.throws(() => validateWorkflow('invalid.yml', { ...workflow, on: { workflow_dispatch: { inputs: declarations } } }), /invalid/);
  for (const [key, declaration] of [['outputs', { value: null }], ['secrets', { required: 'yes' }]]) assert.throws(() => validateWorkflow('invalid.yml', { ...workflow, on: { workflow_call: { [key]: { bad: declaration } } } }), /invalid/);
  assert.throws(() => validateWorkflow('invalid.yml', null), /invalid workflow/);
  for (const jobs of [true, 1, 'jobs', {}]) assert.throws(() => validateWorkflow('invalid.yml', { ...workflow, jobs }), /invalid workflow/);
});

test('reusable matrix resolution matches the actual shell producer for every architecture and project defaults', () => {
  const graph = workflows(); const producer = graph['visual-docs-reusable.yml'].jobs.arches.steps.find(s => s.id === 'read').run;
  const dir = mkdtempSync(join(tmpdir(), 'screencomp-arches-contract-')); const output = join(dir, 'output');
  const scenario = { eventName: 'pull_request', event: { action: 'synchronize' }, classification: {}, head: 'exact-head' };
  try {
    const arches = [...new Set(releaseTargets(graph).map(t => t.startsWith('aarch64') ? 'arm64' : 'x86_64'))];
    for (const projects of [[], [{ id: 'one' }, { id: 'two', current: 'shots/custom', verify: 'shots/repeat', manifest: 'baseline.json', 'gallery-title': 'Two' }]]) {
      writeFileSync(output, '');
      const inputs = { arches: JSON.stringify(arches), projects: JSON.stringify(projects), 'gallery-title': 'Default' };
      execFileSync('bash', ['-c', producer], { cwd: root, env: { ...process.env, ARCHES_OVERRIDE: inputs.arches, PROJECTS_INPUT: inputs.projects, DEFAULT_TITLE: inputs['gallery-title'], GITHUB_OUTPUT: output }, stdio: ['ignore', 'pipe', 'pipe'] });
      const actual = JSON.parse(readFileSync(output, 'utf8').trim().slice('matrix='.length));
      const resolved = resolveRun('visual-docs-reusable.yml', scenario, graph, inputs);
      assert.deepEqual(JSON.parse(resolved.results.arches.outputs.matrix), actual);
    }
    const bad = spawnSync('bash', ['-c', producer], { cwd: root, encoding: 'utf8', env: { ...process.env, ARCHES_OVERRIDE: '["arm64"]', PROJECTS_INPUT: '[{"id":"../bad"}]', DEFAULT_TITLE: 'Default', GITHUB_OUTPUT: output } });
    assert.notEqual(bad.status, 0); assert.match(bad.stderr, /projects needs unique/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('matrix and capture-output boundaries reject malformed shapes and preserve additional include instances', () => {
  for (const matrix of [null, false, 0, '', [], 'null', { os: 'macos-latest' }, { exclude: {} }, { exclude: [null] }, { include: [null] }]) assert.throws(() => matrices(matrix, {}), /matrix/);
  assert.deepEqual(matrices({ os: ['ubuntu-latest'], include: [{ os: 'macos-latest', target: 'arm64' }, { os: 'macos-latest', target: 'arm64-debug' }] }, {}), [{ os: 'ubuntu-latest' }, { os: 'macos-latest', target: 'arm64' }, { os: 'macos-latest', target: 'arm64-debug' }]);
  const graph = workflows(); const scenario = { eventName: 'pull_request', event: { action: 'synchronize' }, head: 'exact-head', classification: {} };
  for (const inputs of [{ arches: '[42]' }, { arches: '["arm64"]', projects: '{}' }, { arches: '["arm64"]', projects: '[{"id":"a","current":"../outside"}]' }]) assert.throws(() => resolveRun('visual-docs-reusable.yml', scenario, graph, inputs), /unresolved capture arches|invalid capture project/);
});

test('supported trigger patterns conform to GitHub documentation and unsupported syntax errors explicitly', () => {
  const fixture = JSON.parse(readFileSync(join(root, '.github/trigger-globs.json'), 'utf8'));
  assert.equal(fixture.schemaVersion, 1);
  assert.match(fixture.source, /^https:\/\/docs.github.com\//);
  for (const row of fixture.cases) for (const [paths, expected] of [[row.matches, true], [row.misses, false]]) for (const path of paths) {
    assert.equal(triggered({ on: { push: { paths: [row.pattern] } } }, { eventName: 'push', event: { ref: 'refs/heads/main' }, paths: [path] }), expected, `${row.pattern}: ${path}`);
  }
  for (const pattern of fixture.unsupported) {
    assert.throws(() => validateWorkflow('unsupported.yml', { on: { push: { paths: [pattern] } }, jobs: { check: { 'runs-on': 'ubuntu-latest' } } }), /unsupported/);
    assert.throws(() => triggered({ on: { push: { paths: [pattern] } } }, { eventName: 'push', event: {}, paths: ['src/a.js'] }), /unsupported/);
  }
});

test('actual workflow routing honors include/ignore filters for branches, tags, paths and downstream names', () => {
  const ci = workflows()['ci.yml'];
  const cases = [
    [{ push: { branches: ['main'] } }, { ref: 'refs/heads/main' }, ['src/lib.rs'], true],
    [{ push: { 'branches-ignore': ['main'] } }, { ref: 'refs/heads/main' }, ['src/lib.rs'], false],
    [{ push: { 'branches-ignore': ['release/**'] } }, { ref: 'refs/heads/main' }, ['src/lib.rs'], true],
    [{ push: { tags: ['v*'] } }, { ref: 'refs/tags/v0.4.10' }, [], true],
    [{ push: { 'tags-ignore': ['v*'] } }, { ref: 'refs/tags/v0.4.10' }, [], false],
    [{ push: { 'tags-ignore': ['v*'] } }, { ref: 'refs/heads/main' }, [], false],
    [{ push: { tags: ['v*'], branches: ['main'] } }, { ref: 'refs/tags/v0.4.10' }, [], true],
    [{ push: { tags: ['v*'], branches: ['main'] } }, { ref: 'refs/heads/main' }, [], true],
    [{ push: { 'tags-ignore': ['private*'], branches: ['main'] } }, { ref: 'refs/tags/v0.4.10' }, [], true],
    [{ push: { tags: ['v*'], paths: ['src/**'] } }, { ref: 'refs/tags/v0.4.10' }, ['README.md'], true],
    [{ push: { branches: ['main'], paths: ['src/**'] } }, { ref: 'refs/heads/main' }, ['README.md'], false],
    [{ push: { branches: ['main'], 'paths-ignore': ['docs/**'] } }, { ref: 'refs/heads/main' }, ['docs/readme.md'], false],
    [{ push: { 'paths-ignore': ['docs/**'] } }, { ref: 'refs/heads/main' }, ['docs/readme.md', 'src/lib.rs'], true],
    [{ push: { branches: ['main'] } }, { ref: 'refs/tags/v0.4.10' }, [], false],
    [{ workflow_run: { workflows: ['Build*'], 'branches-ignore': ['scratch/**'], types: ['completed'] } }, { action: 'completed', workflow_run: { name: 'Builder', head_branch: 'main' } }, [], true],
    [{ workflow_run: { workflows: ['Build*'], 'branches-ignore': ['scratch/**'], types: ['completed'] } }, { action: 'completed', workflow_run: { name: 'Builder', head_branch: 'scratch/test' } }, [], false],
  ];
  for (const [on, event, paths, expected] of cases) {
    const scenario = { eventName: Object.keys(on)[0], event, paths, head: 'exact-head', classification: { isReleaseOnly: false, macosRequired: false }, inputs: {} };
    const graph = { 'ci.yml': validateWorkflow('ci.yml', { ...ci, on }) };
    assert.equal(resolveEvent(scenario, graph).length > 0, expected, JSON.stringify({ on, event, paths }));
  }
});

test('policy outputs resolve the actual workflow mappings instead of substituting classifier fields', () => {
  const graph = workflows(); const scenario = { eventName: 'pull_request', event: { action: 'synchronize' }, head: 'exact-head', classification: { isReleaseOnly: false, macosRequired: true }, paths: [] };
  const ordinary = resolveRun('ci.yml', scenario, graph);
  assert.deepEqual(ordinary.results.policy.outputs, { macosRequired: 'true', isReleaseOnly: 'false' });
  graph['ci.yml'].jobs.policy.outputs.macosRequired = '${{ steps.policy.outputs.isReleaseOnly }}';
  const changedMapping = resolveRun('ci.yml', scenario, graph);
  assert.equal(changedMapping.results.policy.outputs.macosRequired, 'false');
  assert.equal(changedMapping.rows.find(row => row.job === 'check-macos').enabled, false);
});

test('workflow resolution rejects malformed strategy and Darwin environment declarations', () => {
  const scenario = { eventName: 'push', event: {}, head: 'head', classification: {} };
  for (const patch of [{ strategy: 'matrix' }, { strategy: [] }, { strategy: null }, { env: 'targets' }, { env: [] }, { env: { DARWIN_TARGETS: 42 } }, { env: { DARWIN_TARGETS: [] } }]) {
    const workflow = { on: { push: null }, jobs: { build: { 'runs-on': 'macos-15', ...patch } } };
    assert.throws(() => resolveRun('fixture.yml', scenario, { 'fixture.yml': workflow }), /invalid (strategy|environment|Darwin targets)/, JSON.stringify(patch));
  }
});

test('every budget is listed with the report its job uploads, and each way the list could fall behind fails', () => {
  const files = wiringFiles();
  assert.deepEqual(budgetResultProblems(files), []);
  // `edits` are [path, from, to]; the edit must land, or the case would prove nothing.
  const planted = (edits, list) => {
    const changed = { ...files };
    for (const [path, from, to] of edits) {
      assert.ok(changed[path].includes(from), `${path} no longer holds ${from}`);
      changed[path] = changed[path].replace(from, to);
    }
    return budgetResultProblems(changed, list).join('\n');
  };
  const [counts, pool] = budgetResults;
  const ci = '.github/workflows/ci.yml';
  const upload = files[ci].match(/ {6}- name: Upload the budget reports\n(?: {8}.*\n)+/)[0];
  const cases = [
    ['a budgets file missing from the list', [], [counts], /pool-maintenance\/budgets\.yaml has 0 entries/],
    ['a budget missing from the list', [[pool.file, 'budgets:\n', 'budgets:\n  - id: planted\n']], budgetResults, /holds planted, which is not listed/],
    ['a listed budget that is gone', [[pool.file, pool.ids[0], 'renamed']], budgetResults, /does not hold screencomp-pool-maintenance-seconds/],
    ['an unlisted measuring target', [['tools/demo/project.json', '"targets": {', '"targets": { "budgets": { "command": "just _planted" },']], budgetResults, /demo:budgets measures budgets and is not listed/],
    ['a recipe that saves no report', [['justfile', ` ${pool.saves.text}`, '']], budgetResults, /justfile does not save budget-reports\/pool-maintenance\.json/],
    ['a script that saves no report', [[counts.saves.in, `, ${counts.saves.text}`, '']], budgetResults, /run-budgets\.mjs does not save budget-reports\/github-workflows\.json/],
    ['a cached target whose outputs omit the report', [['pool-maintenance/project.json', '"command": "just _pool-maintenance-budgets"', '"command": "just _pool-maintenance-budgets", "cache": true']], budgetResults, /Nx caches pool-maintenance:budgets-host, whose outputs do not name/],
    ['a target the default caches', [['nx.json', '"budgets-host": {\n      "cache": false', '"budgets-host": {\n      "cache": true']], budgetResults, /Nx caches pool-maintenance:budgets-host/],
    ['a gate that no longer selects the target', [['justfile', 'release-check budgets', 'release-check']], budgetResults, /'just check "\$TIER"' does not select budgets/],
    ['a missing upload', [[ci, upload, '']], budgetResults, /does not upload budget-reports\/github-workflows\.json[\s\S]*does not upload budget-reports\/pool-maintenance\.json/],
    ['an upload skipped after a failure', [[ci, "if: always() && matrix.os == 'ubuntu-latest'", "if: matrix.os == 'ubuntu-latest'"]], budgetResults, /after a failure, job check uploads \S+ from \[\]/],
    ['a second system uploading', [[ci, "if: always() && matrix.os == 'ubuntu-latest'", 'if: always()']], budgetResults, /from \[ubuntu-latest,windows-latest\]/],
    ['an unmeasured file with no reason', [], [counts, { file: pool.file, ids: pool.ids, unmeasured: ' ' }], /gives no reason/],
  ];
  for (const [name, edits, list, expected] of cases) assert.match(planted(edits, list), expected, name);
  for (const [path, from, to] of [
    ['nx.json', '"budgets-host": {\n      "cache": false', '"budgets-host": {\n      "cache": "no"'],
    ['pool-maintenance/project.json', '"name": "pool-maintenance"', '"name": 1'],
    [pool.file, 'budgets:\n', 'other:\n'],
    [ci, '      - name: Bootstrap\n        run: just bootstrap', '      - run: [just, bootstrap]'],
  ]) assert.throws(() => planted([[path, from, to]], budgetResults), new RegExp(`${path.replaceAll('.', '\\.')} does not have the shape`));
  assert.equal(planted([['pool-maintenance/project.json', '"command": "just _pool-maintenance-budgets"', `"command": "just _pool-maintenance-budgets", "cache": true, "outputs": ["{workspaceRoot}/${pool.report}"]`]], budgetResults), '', 'a cached target that names its report');
});

test('budget-results collects on every pull request and main push, alone in its group, and no required check waits for it', () => {
  const graph = workflows();
  const onPull = graph['ci.yml'].jobs['budget-results']; const onPush = graph['budget-results.yml'].jobs['budget-results'];
  for (const job of [onPull, onPush]) {
    assert.deepEqual(job.permissions, { contents: 'read', actions: 'read', 'pull-requests': 'write' });
    assert.equal(job.concurrency['cancel-in-progress'], false);
    assert.deepEqual(job.steps, [
      { uses: 'actions/checkout@v4', with: { 'fetch-depth': 0 } },
      { uses: 'nickderobertis/onebudgetspec-github-action@v1', with: { token: '${{ github.token }}', 'collect-only': true, 'saved-results-artifacts': 'budget-check-results-*' } },
    ]);
  }
  const measuring = [...new Set(budgetResults.filter(entry => entry.job).map(entry => entry.job))];
  assert.deepEqual([onPull.needs].flat(), measuring, 'it must wait for every job whose upload it reads');

  for (const action of ['opened', 'synchronize', 'reopened']) assert.ok(triggered(graph['ci.yml'], { eventName: 'pull_request', event: prEvent({ fork: false, branch: 'fix/any', action, base: 'a', head: 'b' }), paths: ['README.md'] }), action);
  for (const result of ['success', 'failure', 'cancelled', 'skipped']) {
    assert.equal(evaluate(onPull.if, { github: { event_name: 'pull_request' } }, [result]), true, result);
    assert.equal(evaluate(onPull.if, { github: { event_name: 'push' } }, [result]), false, 'a push is budget-results.yml\'s');
  }

  const push = graph['budget-results.yml'];
  assert.deepEqual(push.on, { push: { branches: ['main'] } });
  assert.deepEqual(Object.keys(push.jobs), ['budget-results']);
  assert.equal(onPush.needs, undefined); assert.equal(onPush.if, undefined);
  assert.equal(push.concurrency['cancel-in-progress'], false);
  const groups = ['a'.repeat(40), 'b'.repeat(40)].flatMap(sha => [push, onPush].map(level => interpolate(level.concurrency.group, { github: { sha, ref: 'refs/heads/main' } })));
  assert.equal(new Set(groups).size, 4, `two pushes, two groups each: ${groups}`);

  assert.ok(!required.includes('budget-results'));
  for (const [file, workflow] of Object.entries(graph)) for (const [id, job] of Object.entries(workflow.jobs)) assert.ok(![job.needs ?? []].flat().includes('budget-results'), `${file}:${id} waits for budget-results`);
});
