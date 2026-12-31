import { spawn } from 'node:child_process'
import { basename, dirname, isAbsolute, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const name = 'lumadeck-ai-reminders'
export const inject = ['typertGateway']

function executable() {
  const here = dirname(fileURLToPath(import.meta.url))
  if (basename(here) === 'DeepSeekHarness' && basename(dirname(here)) === 'Integrations') {
    return join(here, '..', '..', 'LumaDeck.exe')
  }
  const local = process.env.LOCALAPPDATA
  if (local && isAbsolute(local)) return join(local, 'Programs', 'LumaDeck', 'LumaDeck.exe')
}

// Serial execution keeps a late "clear" from overtaking the next completion.
function sender(exe) {
  let busy = false
  const queue = []
  const env = {}
  for (const key of ['SystemRoot', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA', 'TEMP', 'TMP']) {
    if (process.env[key]) env[key] = process.env[key]
  }
  function pump() {
    if (busy || !queue.length) return
    busy = true
    const finish = () => { busy = false; pump() }
    try {
      const child = spawn(exe, ['--ai-event', 'deepseek', queue.shift()], {
        cwd: dirname(exe), env, stdio: 'ignore', windowsHide: true, shell: false, timeout: 3000,
      })
      // A missing or uninstalled LumaDeck must never stop a Harness turn.
      child.once('error', () => {})
      child.once('close', finish)
    } catch {
      finish()
    }
  }
  return {
    send(status) {
      if (queue.length >= 8) queue.shift()
      queue.push(status)
      pump()
    },
    dispose() { queue.length = 0 },
  }
}

export function apply(ctx) {
  const exe = executable()
  if (!exe || process.platform !== 'win32') return
  const output = sender(exe)
  let waiting = false
  ctx.on('session/event', (session, event) => {
    // Never materialize a session log, inspect a prompt, or forward event data.
    if (event.type !== 'turn/end' || session.header?.origin === 'subagent') return
    switch (event.data?.reason?.kind) {
      case 'completed': output.send('completed'); break
      case 'error': output.send('failed'); break
      case 'aborted': output.send('clear'); break
      default: return
    }
    waiting = false
  }, { global: true })
  ctx.effect(() => {
    // Same metadata projection as Harness's SessionController. Only requests
    // forwarded to a human count, not automatic decisions or a tool starting.
    const timer = setInterval(() => {
      let active
      try {
        active = ctx.typertGateway.getPendingRemoteEvents().some(
          ({ event }) => event === 'approval/request' || event === 'user-questions/request',
        )
      } catch {
        return // The gateway can disappear during a plugin reload.
      }
      if (active === waiting) return
      waiting = active
      output.send(active ? 'approval' : 'clear')
    }, 1000)
    timer.unref()
    return () => {
      clearInterval(timer)
      output.dispose()
    }
  }, 'LumaDeck reminders')
}
