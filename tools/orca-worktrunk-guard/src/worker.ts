// A guard: Orca asks this worker before it types text into a terminal (terminal.send).
// Orca transpiles this file when it loads: no build step.
//
// Item 491: worktrunk is the one worktree manager. A raw `git worktree`
// mutation or Orca's own worktree route is refused here, at the last point
// before the command reaches a shell; `wt` (worktrunk) passes.
import type { OrcaWorkerApi } from 'orca/worker'

const SEGMENT = /[;|&\n]/

function segments(text: string): string[] {
  return text.split(SEGMENT).map((s) => s.trim()).filter(Boolean)
}

function words(segment: string): string[] {
  const out = segment
    .split(/\s+/)
    .map((w) => w.replace(/^['"]|['"]$/g, ''))
    .filter(Boolean)
  while (out[0] === 'sudo' || out[0] === 'env' || out[0] === 'command' || out[0] === 'exec') {
    out.shift()
    while (out[0] && out[0].includes('=') && !out[0].startsWith('-')) out.shift()
  }
  return out
}

// The refused route, if this command takes one.
export function refusal(text: string): string | null {
  for (const segment of segments(text)) {
    const w = words(segment)
    let index = 0
    if (w[index] === 'git') {
      index = 1
      while (w[index] === '-C' || w[index] === '-c') index += 2
      if (w[index] !== 'worktree') continue
      const op = w.slice(index + 1).find((x) => !x.startsWith('-'))
      if (!op || op === 'list') continue
      return `raw \`git worktree ${op}\` is refused: worktrunk owns worktrees. Use \`wt switch --create <branch>\`, \`wt merge <target>\` or \`wt remove <branch>\`.`
    }
    if (w[index] === 'orca' || w[index] === 'orca-ide') {
      if (w[index + 1] !== 'worktree') continue
      const op = w.slice(index + 2).find((x) => !x.startsWith('-'))
      if (!op || ['list', 'show', 'ps', 'current'].includes(op)) continue
      return `Orca's own \`worktree ${op}\` route is refused: create and remove the checkout with worktrunk (\`wt\`).`
    }
  }
  return null
}

export default function activate(orca: OrcaWorkerApi): void {
  orca.hooks.on('terminal.send', (event) => {
    // Decide first: an awaited call before returning could fail or time out and let it through.
    const reason = refusal(event.text)
    if (reason) {
      orca.log(`blocked in ${event.terminalId}: ${reason}`)
      return { deny: reason }
    }
    // Returning nothing passes the send on unchanged.
    return undefined
  })
}
