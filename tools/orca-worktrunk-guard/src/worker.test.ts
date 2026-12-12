// Runs the hook as Orca would, with this worker as the only plugin in the chain.
import { assert, mountWorker, test } from 'orca/testing'
import * as main from './worker'

const send = (text: string) => ({ terminalId: 't1', text, enter: true, inputKind: 'driving' as const })

test('negative control: refuses raw git and Orca worktree mutations', async () => {
  const worker = await mountWorker(main)
  for (const command of [
    'git worktree add ../topic',
    'git -C /repo worktree remove ../topic',
    'orca worktree create --name topic',
    'orca worktree rm --worktree x'
  ]) {
    const decision = await worker.hooks.fire('terminal.send', send(command))
    assert.equal(decision.kind, 'deny', command)
  }
  await worker.deactivate()
})

test('positive control: passes worktrunk and ordinary commands unchanged', async () => {
  const worker = await mountWorker(main)
  for (const command of ['wt switch --create topic', 'wt list', 'git worktree list', 'ls -la']) {
    const decision = await worker.hooks.fire('terminal.send', send(command))
    assert.deepEqual(decision, { kind: 'continue', event: send(command) }, command)
  }
  await worker.deactivate()
})
