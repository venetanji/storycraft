import {createHash} from 'node:crypto';
import {mkdir, open, unlink} from 'node:fs/promises';
import {join} from 'node:path';
import {isDeepStrictEqual} from 'node:util';

const check = (ok, message) => { if (!ok) throw Error(message); };
const keys = steps => steps.map(step => step.key).sort();
const pending = step => step.state === 'pending' && !step.requestId && !(step.outputIds ?? []).length;

async function syncDirectory(path) {
  if (process.platform === 'win32') return;
  const directory = await open(path, 'r');
  try { await directory.sync(); }
  finally { await directory.close(); }
}

async function continueScope(call, criteria, run, root, verify) {
  if (!run.steps.some(pending)) return {run, continuation: 'not_needed'};
  check(typeof root === 'string' && root, 'A workspace data directory is required.');
  const path = join(root, 'studio-canvas-scope-continuations');
  await mkdir(path, {recursive:true, mode:0o700});
  await syncDirectory(root);
  const progress = run.steps.map(step => [step.key,step.state,step.requestId ?? null,step.outputIds ?? []])
    .sort((a,b) => a[0].localeCompare(b[0]));
  const intent = {criteria, progress};
  const id = createHash('sha256').update(JSON.stringify(intent)).digest('hex');
  const marker = join(path, id + '.json');
  let file;
  try { file = await open(marker, 'wx', 0o600); }
  catch (error) {
    if (error.code === 'EEXIST') return {run, continuation:'recovery_required'};
    throw error;
  }
  try {
    await file.writeFile(JSON.stringify(intent) + '\n');
    await file.sync();
  } finally { await file.close(); }
  await syncDirectory(path);
  let updated;
  try { updated = verify(await call('resume_canvas_submissions', criteria)); }
  catch {
    // Studio can accept some steps before losing the continuation response.
    try { run = verify(await call('get_canvas_run', criteria)); }
    catch { /* Preserve the last verified snapshot and the intent. */ }
    return {run, continuation:'recovery_required'};
  }
  // Only a verified reply permits another request at this same observed state.
  await unlink(marker);
  await syncDirectory(path);
  return {run:updated, continuation:'confirmed'};
}

// One Studio read per saved run, even when dozens of cards share it.
export async function reconcileRun(params, {local, withStudio, root}) {
  const {project_id, canvas_id, run_id, approved_quote: quote} = params;
  check(typeof run_id === 'string' && run_id, 'Use the exact saved Studio run ID.');
  const shouldContinue = params.continue_pending === true;
  check(!shouldContinue || params.confirm === true,'Continuation requires explicit confirmation.');
  const {project} = await local('projects.get', {project_id});
  const board = project.id === project_id && project.board_library?.boards.find(b => b.id === canvas_id);
  check(board, 'Load the Studio canvas in this project first.');
  const {steps, detail, maxCredits, waiting} = quote ?? {};
  // Waiting is a snapshot at approval time. Only the verified run reflects current progress.
  check(quote?.projectId === canvas_id && quote.mode === 'all' &&
    Number.isSafeInteger(waiting) && waiting >= 0 && waiting === (detail?.waiting ?? 0) &&
    Number.isFinite(maxCredits) && maxCredits >= 0 && maxCredits === detail?.credits &&
    Array.isArray(steps) && steps.length > 0 && steps.length <= 100 &&
    Array.isArray(detail?.steps) && isDeepStrictEqual(keys(steps), keys(detail.steps)),
  'Use the saved approval for this complete canvas run.');
  const targets = steps.filter(step => step.state !== 'reused');
  const cards = new Map(board.cards.map(card => [card.id, card]));
  const expected = keys(steps);
  check(new Set(expected).size === expected.length && targets.length > 0 &&
    targets.every(step => typeof step.key === 'string' &&
      /^[^:]+:(image|sheet|video)$/.test(step.key) && cards.has(step.key.split(':')[0])),
  'The saved scope contains unknown or duplicate targets.');
  const criteria = {projectId:canvas_id,runId:run_id};
  const verify = result => {
    check(result.projectId === canvas_id && result.run?.id === run_id &&
      Number.isFinite(result.run.maxCredits) && result.run.maxCredits >= 0 &&
      result.run.maxCredits <= maxCredits && Array.isArray(result.run.steps) &&
      isDeepStrictEqual(keys(result.run.steps), expected),
    'Studio run identity, scope or budget differs from the saved approval.');
    return result.run;
  };
  const scope = ['get_canvas_run'];
  if (shouldContinue) scope.push('resume_canvas_submissions');
  const {run, continuation} = await withStudio(async call => {
    const current = verify(await call('get_canvas_run', criteria));
    return shouldContinue && ['active','pending'].includes(current.state)
      ? continueScope(call, criteria, current, root, verify)
      : {run:current, continuation:'not_needed'};
  }, scope);
  const byKey = new Map(run.steps.map(step => [step.key, step]));
  const changed = [];
  for (const target of targets) {
    const step = byKey.get(target.key);
    const [node_id, kind] = step.key.split(':');
    const outputs = (step.outputIds ?? []).map(assetId => ({
      assetId, kind, nodeId: node_id, requestId: step.requestId ?? null,
    }));
    if (pending(step) || (step.state === 'waiting_selection' && !step.requestId && !outputs.length)) continue;
    const current = cards.get(node_id).runs?.find(entry => entry.run_id === run_id);
    if (current?.status === step.state && (!outputs.length || isDeepStrictEqual(current.outputs, outputs))) continue;
    const operation_id = 'canvas-reconcile:' + createHash('sha256')
      .update(JSON.stringify([project_id, canvas_id, run_id, step.key, step.state, step.requestId, outputs]))
      .digest('hex');
    await local('canvas.record_run', {
      project_id, canvas_id, node_id, run_id, operation_id, status: step.state, outputs,
    });
    changed.push(node_id);
  }
  return {projectId:canvas_id, run, recorded_node_ids:changed, continuation};
}
