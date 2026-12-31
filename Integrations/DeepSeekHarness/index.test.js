import assert from 'node:assert/strict'
import childProcess from 'node:child_process'
import { EventEmitter } from 'node:events'
import { syncBuiltinESMExports } from 'node:module'
import { isAbsolute } from 'node:path'
import { test } from 'node:test'
import { apply, inject } from './index.js'

function fixture(t) {
  const calls = []
  let poll, listener, stop
  const gateway = { getPendingRemoteEvents: () => [] }
  const child = t.mock.method(childProcess, 'spawn', (exe, args, options) => {
    const handle = new EventEmitter()
    calls.push({ handle, exe, args, options })
    return handle
  })
  syncBuiltinESMExports()
  t.after(() => { child.mock.restore(); syncBuiltinESMExports() })
  t.mock.method(globalThis, 'setInterval', (fn, delay) => {
    assert.equal(delay, 1000)
    poll = fn
    return { unref() {} }
  })
  t.mock.method(globalThis, 'clearInterval', () => { poll = null })
  apply({
    typertGateway: gateway,
    on(type, fn, options) {
      assert.equal(type, 'session/event')
      assert.equal(options.global, true)
      listener = fn
    },
    effect(start) { stop = start() },
  })
  return {
    calls, gateway, listener, stop,
    poll: () => poll(),
    get disposed() { return !poll },
    end: (kind, origin) => listener({ header: { origin } }, {
      type: 'turn/end', data: { reason: { kind, get error() { assert.fail('error detail') } } },
    }),
    settle() { calls.at(-1).handle.emit('close', 0) },
    states: () => calls.map(({ args }) => args[2]),
  }
}

test('only live foreground-level terminal kinds map to fixed arguments', t => {
  assert.deepEqual(inject, ['typertGateway'])
  const f = fixture(t)
  f.listener({}, { type: 'message', get data() { assert.fail('message body') } })
  f.listener({}, { type: 'approval/asked', get data() { assert.fail('auto decision') } })
  f.end('completed', 'subagent')
  for (const kind of ['forked', 'interrupted', 'unknown', 'blocked']) f.end(kind)
  assert.equal(f.calls.length, 0)
  f.end('completed')
  f.end('error')
  f.end('aborted')
  assert.equal(f.calls.length, 1)
  f.settle()
  f.settle()
  assert.deepEqual(f.states(), ['completed', 'failed', 'clear'])
  for (const { exe, args, options } of f.calls) {
    assert.ok(isAbsolute(exe))
    assert.match(exe, /LumaDeck\.exe$/)
    assert.deepEqual(args, ['--ai-event', 'deepseek', args[2]])
    assert.equal(options.shell, false)
    assert.equal(options.stdio, 'ignore')
    assert.equal(options.windowsHide, true)
    assert.ok(Object.keys(options.env).every(key =>
      ['SystemRoot', 'LOCALAPPDATA', 'USERPROFILE', 'APPDATA', 'TEMP', 'TMP'].includes(key)))
  }
})

test('remote confirmation and questions are coalesced until settled', t => {
  const f = fixture(t)
  let events = ['other']
  f.gateway.getPendingRemoteEvents = () => events.map(event => ({
    event, get agentId() { assert.fail('identity') }, get data() { assert.fail('payload') },
  }))
  f.poll()
  events.push('approval/request')
  f.poll()
  f.poll()
  f.settle()
  events = []
  f.poll()
  f.settle()
  events = ['user-questions/request']
  f.poll()
  f.settle()
  f.end('completed')
  f.settle()
  events = []
  f.poll()
  assert.deepEqual(f.states(), ['approval', 'clear', 'approval', 'completed'])
})

test('missing receiver, hot reload and unload do not interrupt Harness', t => {
  const f = fixture(t)
  f.gateway.getPendingRemoteEvents = () => { throw new Error('gateway stopped') }
  f.poll()
  f.end('completed')
  f.calls[0].handle.emit('error', new Error('ENOENT'))
  f.settle()
  f.end('error')
  f.end('aborted')
  f.stop()
  f.settle()
  assert.equal(f.disposed, true)
  assert.deepEqual(f.states(), ['completed', 'failed'])
})
