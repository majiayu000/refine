import { expect, test } from 'bun:test'
import { setOutboxFields } from './outbox-storage'

function storageWithLimit(limit: number, message = 'QUOTA_BYTES quota exceeded') {
  let state: Record<string, unknown> = { preference: 'keep' }
  let writes = 0
  const size = (value: unknown) => new TextEncoder().encode(JSON.stringify(value)).length
  return {
    async set(fields: Record<string, unknown>) {
      writes++
      const next = { ...state, ...fields }
      if (size(next) > limit) throw new Error(message)
      state = next
    },
    async getBytesInUse(key: string) {
      return key in state ? size(state[key]) : 0
    },
    read: () => state,
    writes: () => writes,
  }
}

for (const quota of ['QUOTA_BYTES quota exceeded', 'Resource::kQuotaBytes quota exceeded']) {
  test(`an earlier preview yields to a second durable capture: ${quota}`, async () => {
    const storage = storageWithLimit(2300, quota)
    const first = 'a'.repeat(1000)
    const second = 'b'.repeat(1000)
    await storage.set({ outbox: [first], lastExtracted: { content: first } })
    await setOutboxFields(storage, { outbox: [first, second], stats: { todayExtracted: 2 } })
    expect(storage.read()).toEqual({ preference: 'keep', outbox: [first, second],
      stats: { todayExtracted: 2 }, lastExtracted: null })
  })
}

test('a storage failure does not erase the only preview or alter a durable row', async () => {
  for (const message of ['QUOTA_BYTES quota exceeded', 'storage offline']) {
    const storage = storageWithLimit(400, message)
    const previous = { outbox: ['first'], lastExtracted: { content: 'first' } }
    await storage.set(previous)
    await expect(setOutboxFields(storage, { outbox: ['first', 'x'.repeat(1000)] })).rejects.toThrow(message)
    expect(storage.read()).toEqual({ preference: 'keep', ...previous })
    expect(storage.writes()).toBe(message.startsWith('QUOTA') ? 3 : 2)
  }
})

test('spare space preserves the preview and no preview means no quota retry', async () => {
  const storage = storageWithLimit(400)
  await storage.set({ lastExtracted: { content: 'first' } })
  await setOutboxFields(storage, { outbox: ['first', 'second'] })
  expect(storage.read().lastExtracted).toEqual({ content: 'first' })
  expect(storage.writes()).toBe(2)

  const empty = storageWithLimit(400)
  await expect(setOutboxFields(empty, { outbox: ['x'.repeat(1000)] })).rejects.toThrow('quota exceeded')
  expect(empty.writes()).toBe(1)
})

test('a failed preview size check keeps the original quota signal', async () => {
  const storage = storageWithLimit(400)
  const inaccessible = { ...storage, async getBytesInUse() { throw new Error('size unavailable') } }
  await expect(setOutboxFields(inaccessible, { outbox: ['x'.repeat(1000)] })).rejects.toThrow('quota exceeded')
  expect(storage.writes()).toBe(1)
})
