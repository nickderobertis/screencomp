import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { evaluate, interpolate, matrices, root, validateWorkflow } from './workflow-graph.mjs';

/**
 * Every budgets file here. A measured one names the Nx target that measures it,
 * that target's whole recipe, the report it saves (`saves` is the text that saves
 * it, and where), and the ci.yml job and step that run the target; that job uploads
 * the report from Linux. One this CI does not measure is `{ file, ids, unmeasured }`,
 * `unmeasured` being the reason.
 */
export const budgetResults = [
  {
    file: '.github/budgets.yaml',
    ids: ['screencomp-macos-jobs-per-run', 'screencomp-macos-runs-per-change'],
    target: 'github-workflows:budgets',
    command: 'node .github/run-budgets.mjs',
    saves: { in: '.github/run-budgets.mjs', text: "saveResults: 'budget-reports/github-workflows.json'" },
    report: 'budget-reports/github-workflows.json',
    job: 'check',
    step: 'just check "$TIER"',
  },
  {
    file: 'pool-maintenance/budgets.yaml',
    ids: ['screencomp-pool-maintenance-seconds'],
    target: 'pool-maintenance:budgets-host',
    command: './node_modules/.bin/onebudgetspec check pool-maintenance/budgets.yaml --save-results budget-reports/pool-maintenance.json',
    saves: { in: 'justfile', text: '--save-results budget-reports/pool-maintenance.json' },
    report: 'budget-reports/pool-maintenance.json',
    job: 'check',
    step: 'just budgets-host "$HOST_BUDGETS"',
  },
];

/** The text of each file the list is compared with, by repository path. */
export function wiringFiles() {
  const paths = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', ':(glob)**/budgets.yaml', ':(glob)**/project.json', 'nx.json', 'justfile', '.github/workflows/ci.yml', '.github/run-budgets.mjs'], { cwd: root, encoding: 'utf8' }).split('\0').filter(Boolean);
  return Object.fromEntries(paths.map(path => [path, readFileSync(join(root, path), 'utf8').replaceAll('\r\n', '\n')]));
}

const object = value => value !== null && typeof value === 'object' && !Array.isArray(value);
const target = value => object(value) && ['undefined', 'boolean'].includes(typeof value.cache) && ['undefined', 'string'].includes(typeof value.command) && (value.outputs === undefined || (Array.isArray(value.outputs) && value.outputs.every(output => typeof output === 'string')));
const targets = value => value === undefined || (object(value) && Object.values(value).every(target));
const step = value => object(value) && ['run', 'uses'].every(key => ['undefined', 'string'].includes(typeof value[key])) && (value.with === undefined || object(value.with));

/** `value` when `valid`, else an error naming the file whose shape is wrong. */
function shaped(path, value, valid) {
  if (!valid) throw new Error(`${path} does not have the shape the budget list is compared with`);
  return value;
}

/** The parts of `files` the list is compared with, parsed and shape-checked. */
function parseWiring(files) {
  const parsed = suffix => Object.entries(files).filter(([path]) => path.split('/').at(-1) === suffix);
  const projects = parsed('project.json').map(([path, text]) => {
    const project = JSON.parse(text);
    return shaped(path, project, object(project) && typeof project.name === 'string' && targets(project.targets));
  });
  const budgetIds = Object.fromEntries(parsed('budgets.yaml').map(([path, text]) => {
    const budgets = parse(text)?.budgets;
    return [path, shaped(path, budgets, Array.isArray(budgets) && budgets.every(budget => typeof budget?.id === 'string')).map(budget => budget.id)];
  }));
  const nx = JSON.parse(files['nx.json']);
  const { targetDefaults } = shaped('nx.json', nx, object(nx) && targets(nx.targetDefaults));
  const ci = '.github/workflows/ci.yml';
  const { jobs } = validateWorkflow(ci, parse(files[ci]));
  shaped(ci, jobs, Object.values(jobs).every(job => job.steps === undefined || (Array.isArray(job.steps) && job.steps.every(step))));
  return { files, projects, budgetIds, targetDefaults, jobs };
}

const code = text => text.split('\n').map(line => line.trim()).filter(line => line && !/^(#|\/\/)/.test(line));

/** The code lines of the recipe Linux runs under `name`, or null. */
function linuxRecipe(justfile, name) {
  const lines = justfile.split('\n');
  for (const [at, line] of lines.entries()) {
    if (!new RegExp(`^${name}(\\s[^:]*)?:`).test(line)) continue;
    const attributes = [];
    for (let i = at - 1; lines[i]?.startsWith('['); i--) attributes.push(lines[i]);
    if (attributes.some(a => /^\[(macos|windows)\]$/.test(a)) && !attributes.includes('[linux]')) continue;
    const end = lines.findIndex((next, i) => i > at && /^\S/.test(next));
    return code(lines.slice(at + 1, end < 0 ? undefined : end).join('\n'));
  }
  return null;
}

const holds = (path, report) => path === report || (path.endsWith('/') && report.startsWith(path));

/** The runners on which `step` still runs once an earlier step of its job failed. */
function runnersAfterFailure(job, step) {
  const condition = String(step.if ?? 'success()');
  const gated = /\b(always|success|failure|cancelled)\(/.test(condition);
  return matrices(job.strategy?.matrix, {}).filter(matrix => gated && evaluate(condition, { matrix }, ['failure'])).map(matrix => interpolate(job['runs-on'], { matrix }));
}

function measuredProblems(entry, { files, projects, targetDefaults, jobs }) {
  const problems = [];
  const [project, name] = entry.target.split(':');
  const declared = projects.find(p => p.name === project)?.targets?.[name];
  if (!declared) return [`Nx has no target ${entry.target}`];
  const recipe = linuxRecipe(files.justfile, String(declared.command).replace(/^just /, ''));
  if (recipe?.length !== 1 || recipe[0] !== entry.command) problems.push(`${entry.target} does not run exactly '${entry.command}'`);
  if (!entry.saves.text.includes(entry.report) || !code(files[entry.saves.in] ?? '').some(line => line.includes(entry.saves.text))) problems.push(`${entry.saves.in} does not save ${entry.report}`);

  const effective = { ...targetDefaults?.[name], ...declared };
  const outputs = (effective.outputs ?? []).map(output => output.replace('{workspaceRoot}/', ''));
  if (effective.cache && !outputs.some(output => holds(output, entry.report))) problems.push(`Nx caches ${entry.target}, whose outputs do not name ${entry.report}`);

  const selections = (linuxRecipe(files.justfile, entry.step.split(' ')[1]) ?? []).flatMap(line => line.split(' -t ').slice(1)).map(rest => rest.split(/\s+/));
  if (!selections.length || !selections.every(targets => targets.includes(name))) problems.push(`'${entry.step}' does not select ${name}`);
  const job = jobs[entry.job];
  const measured = job?.steps?.findIndex(step => step.run === entry.step) ?? -1;
  if (measured < 0) return [...problems, `job ${entry.job} does not run '${entry.step}'`];
  const uploads = job.steps.slice(measured + 1).filter(step => step.uses?.startsWith('actions/upload-artifact@') && step.with?.name === `budget-check-results-${entry.job}` && String(step.with.path).split('\n').some(path => holds(path.trim(), entry.report)));
  if (uploads.length !== 1) return [...problems, `job ${entry.job} does not upload ${entry.report} once as budget-check-results-${entry.job}`];
  const runners = runnersAfterFailure(job, uploads[0]);
  if (runners.length !== 1 || !runners[0].startsWith('ubuntu-')) problems.push(`after a failure, job ${entry.job} uploads ${entry.report} from [${runners}], not from Linux alone`);
  return problems;
}

/** What `list` gets wrong about the repository in `files`, one line each; empty when it holds. */
export function budgetResultProblems(files, list = budgetResults) {
  const problems = [];
  const wiring = parseWiring(files);
  for (const file of new Set([...Object.keys(wiring.budgetIds), ...list.map(entry => entry.file)])) {
    const entries = list.filter(entry => entry.file === file);
    if (entries.length !== 1) { problems.push(`${file} has ${entries.length} entries, not one`); continue; }
    const ids = wiring.budgetIds[file];
    if (!ids) { problems.push(`${file} is listed and does not exist`); continue; }
    for (const id of ids) if (!entries[0].ids.includes(id)) problems.push(`${file} holds ${id}, which is not listed`);
    for (const id of entries[0].ids) if (!ids.includes(id)) problems.push(`${file} does not hold ${id}, which is listed`);
  }
  for (const project of wiring.projects) for (const name of Object.keys(project.targets ?? {})) {
    const id = `${project.name}:${name}`;
    if (name.startsWith('budgets') && !list.some(entry => entry.target === id)) problems.push(`${id} measures budgets and is not listed`);
  }
  for (const entry of list) {
    if (!('unmeasured' in entry)) problems.push(...measuredProblems(entry, wiring));
    else if (typeof entry.unmeasured !== 'string' || !entry.unmeasured.trim()) problems.push(`${entry.file} gives no reason for not being measured`);
  }
  return problems;
}
