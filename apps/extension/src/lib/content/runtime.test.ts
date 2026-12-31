import { expect, test } from 'bun:test'
import { OutboxRuntime, type OutboxSnapshot } from '../outbox-runtime'
import { persistAndEnqueueConversation } from './runtime'
import type { ConversationPayload } from '../types'

for (const [cap, queued, cached, callback] of [
  [8192, true, false, 'ok'], [16384, true, true, 'ok'], [2048, false, false, 'ok'],
  [16384, true, true, 'throw'], [16384, true, true, 'reject'], [2048, false, false, 'throw'],
] as const) {
  test(`capture and preview under a ${cap}-byte storage budget (callback: ${callback})`, async () => {
    const previous = Object.getOwnPropertyDescriptor(globalThis, 'chrome')
    const values: Record<string, unknown> = {}
    let enqueueCalls = 0
    let callbackCalls = 0
    const local = {
      async get(keys: string[]) {
        return Object.fromEntries(keys.map(key => [key, values[key]]))
      },
      async set(part: Record<string, unknown>) {
        const updated = { ...values, ...part }
        if (JSON.stringify(updated).length > cap) throw new Error('QUOTA_BYTES quota exceeded')
        Object.assign(values, part)
      },
    }
    const service = new OutboxRuntime({
      storage: {
        async load() {
          return structuredClone((values.snapshot as OutboxSnapshot | undefined) ?? {
            stats: { totalItems: 0, todayExtracted: 0 }, outbox: [], syncState: {},
          })
        },
        async save(snapshot) { await local.set({ snapshot }) },
      },
      async upload() { throw new Error('test must stay offline') },
      retryBaseDelayMs: 1, retryMaxDelayMs: 1, syncingRecoveryStaleMs: 60_000,
    })
    Object.defineProperty(globalThis, 'chrome', { configurable: true, value: {
      storage: { local },
      runtime: {
        sendMessage(message: { payload: ConversationPayload }, reply: (v: unknown) => void) {
          enqueueCalls++
          void service.enqueue(message.payload).then(() => reply({ queued: true }),
            (err: Error) => reply({ queued: false, message: err.message }))
        },
      },
    } })
    try {
      const content = 'x'.repeat(5000)
      const result = await persistAndEnqueueConversation({
        content, source: 'claude', url: 'https://example.test/chat', title: 'Synthetic',
        onQueued() {
          callbackCalls++
          if (callback === 'throw') throw new Error('history unavailable')
          if (callback === 'reject') return Promise.reject(new Error('history unavailable'))
        },
      })
      expect(result).toEqual(queued ? { success: true, length: 5000 }
        : { success: false, message: 'QUOTA_BYTES quota exceeded' })
      const { outbox, stats } = await service.readSnapshot()
      expect(outbox.map(row => [row.status, row.payload.content])).toEqual(queued ? [['pending', content]] : [])
      expect(stats.todayExtracted).toBe(queued ? 1 : 0)
      expect(Boolean(values.lastExtracted)).toBe(cached)
      expect(enqueueCalls).toBe(1)
      expect(callbackCalls).toBe(queued ? 1 : 0)
    } finally {
      if (previous) Object.defineProperty(globalThis, 'chrome', previous)
      else Reflect.deleteProperty(globalThis, 'chrome')
    }
  })
}
