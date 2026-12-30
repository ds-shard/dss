// Self-test for the script inside .github/workflows/land.yml: what it does with a PR that left the
// Merge Queue. Runs that very text against a stub of GitHub; makes no network calls.
// Called by land.test.sh.

import { readFileSync } from 'node:fs';

const workflow = readFileSync(process.argv[2], 'utf8');
const script = workflow.split(/^ +script: \|\n/m)[1].replace(/^ {12}/gm, '');
const AsyncFunction = (async () => {}).constructor;
const run = new AsyncFunction('github', 'context', 'core', 'process', 'fetch', script);

const green = [...workflow.matchAll(/statusOf\('([^']+)'\)/g)].map(([, name]) => (
  { name, status: 'completed', conclusion: 'success', started_at: '1' }));
const at = (minute) => `2026-12-30T10:${String(minute).padStart(2, '0')}:00Z`;
const labeled = (minute, name = 'land') => ({ createdAt: at(minute), label: { name } });
const removed = (minute, reason) => ({ createdAt: at(minute), reason });

// What the script does with a PR that has `land`, green checks and these events.
async function outcome(nodes, entry = null) {
  const did = [];
  const github = {
    graphql: async () => ({
      repository: { pullRequest: { mergeQueueEntry: entry, timelineItems: { nodes } } },
    }),
    rest: {
      checks: { listForRef: async () => ({ data: { check_runs: green } }) },
      issues: {
        removeLabel: async ({ name }) => did.push(`-${name}`),
        createComment: async ({ body }) => did.push(body),
      },
    },
  };
  const context = {
    repo: { owner: 'o', repo: 'r' },
    graphqlUrl: 'stub',
    payload: {
      repository: { default_branch: 'main', html_url: 'stub' },
      pull_request: {
        number: 7, node_id: 'id', state: 'open', draft: false,
        labels: [{ name: 'land' }], base: { ref: 'main' }, head: { sha: 'sha' },
      },
    },
  };
  const core = { info() {}, warning: (text) => did.push(`warning: ${text}`) };
  const fetch = async () => {
    did.push('queued');
    return {
      status: 200,
      json: async () => ({
        data: { enqueuePullRequest: { mergeQueueEntry: { id: 'e', position: 1, state: 'QUEUED' } } },
      }),
    };
  };
  await run(github, context, core, { env: { MERGE_QUEUE_TOKEN: 'stub' } }, fetch);
  return did;
}

const BY_HAND = 'out of the Merge Queue by hand';
const BY_QUEUE = (reason) => `The Merge Queue dropped this PR (\`${reason}\`)`;
const cases = [
  ['never queued', [labeled(1)], ['queued']],
  ['taken out by hand', [labeled(1), removed(2, 'manual')], ['-land', BY_HAND]],
  ['taken out by hand, `land` put back', [labeled(1), removed(2, 'manual'), labeled(3)], ['queued']],
  ['another label is not `land`', [labeled(1), removed(2, 'manual'), labeled(3, 'P2')], ['-land', BY_HAND]],
  ['taken out and put back by hand', [labeled(1), removed(2, 'manual')], [], { position: 1, state: 'QUEUED' }],
  // #550 on 2026-12-29: it had been in the queue again since the removal by hand.
  ['by hand, then a conflict', [labeled(1), removed(2, 'manual'), removed(3, 'merge_conflict')], ['queued']],
  ['a conflict', [labeled(1), removed(2, 'merge_conflict')], ['queued']],
  ['failed checks', [labeled(1), removed(2, 'failed_checks')], ['-land', BY_QUEUE('failed_checks')]],
  ['failed checks, fixed', [labeled(1), removed(2, 'failed_checks'), labeled(3)], ['queued']],
  ['failed checks, then a conflict', [labeled(1), removed(2, 'failed_checks'), removed(3, 'merge_conflict')],
    ['-land', BY_QUEUE('failed_checks')]],
  ['timed out', [labeled(1), removed(2, 'checks_timed_out')], ['-land', BY_QUEUE('checks_timed_out')]],
  ['no reason given', [labeled(1), removed(2, null)], ['queued']],
  ['by hand, then no reason given', [labeled(1), removed(2, 'manual'), removed(3, null)], ['queued']],
];

let failed = false;
for (const [name, nodes, want, entry] of cases) {
  const got = await outcome(nodes, entry);
  if (got.length !== want.length || !want.every((part, i) => got[i].includes(part))) {
    console.log(`FAIL [land.yml, ${name}]: did ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
    failed = true;
  }
}
process.exit(failed ? 1 : 0);
