import { describe, expect, test } from 'bun:test'

import { OutboxRuntime, type OutboxSnapshot, type OutboxStorage } from './outbox-runtime'
import type { ConversationPayload, OutboxItem } from './types'
import type { CloudUploadResult } from './cloud-contract'

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

function memoryStorage(initial?: Partial<OutboxSnapshot>): OutboxStorage & {
  current(): OutboxSnapshot
  readonly loads: number
} {
  let snapshot: OutboxSnapshot = {
    stats: { totalItems: 0, todayExtracted: 0 },
    outbox: [],
    syncState: {},
    ...initial,
  }
  let loads = 0
  return {
    async load() {
      loads += 1
      return structuredClone(snapshot)
    },
    async save(next) {
      snapshot = structuredClone(next)
    },
    current() {
      return structuredClone(snapshot)
    },
    get loads() {
      return loads
    },
  }
}

function payload(content: string): ConversationPayload {
  return {
    content,
    url: `https://example.test/${content}`,
    source: 'chatgpt',
    capturedAt: 1,
  }
}

function runtime(
  storage: OutboxStorage,
  upload: (item: OutboxItem) => Promise<{ success: boolean; conversationId?: string }>,
  counters?: { uploadCalls: number },
  now: () => number = () => 10_000,
) {
  let sequence = 0
  return new OutboxRuntime({
    storage,
    async upload(item) {
      if (counters) counters.uploadCalls += 1
      return upload(item)
    },
    now,
    randomUUID: () => `uuid-${++sequence}`,
    retryBaseDelayMs: 1,
    retryMaxDelayMs: 10,
    syncingRecoveryStaleMs: 60_000,
  })
}

describe('OutboxRuntime', () => {
  test('a capture after local midnight starts a new day even without an alarm', async () => {
    const storage = memoryStorage()
    let now = new Date(2026, 4, 1, 23, 59).getTime()
    const service = runtime(storage, async () => ({ success: true }), undefined, () => now)
    await service.enqueue(payload('yesterday'))
    now += 2 * 60 * 1_000
    await service.enqueue(payload('today'))
    await service.requestFlush(false)
    const snapshot = storage.current()
    expect(snapshot.stats.todayExtracted).toBe(1)
    expect(snapshot.stats.totalItems).toBe(2)
    expect(snapshot.outbox.map((item) => item.status)).toEqual(['sent', 'sent'])
  })

  test('a delayed same-day alarm cannot erase new saves', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async () => ({ success: true }))
    await service.enqueue(payload('one'))
    await service.enqueue(payload('two'))
    const before = storage.current()
    await service.resetDailyStats()
    expect(storage.current()).toEqual(before)
  })

  test('an idle flush rolls the date without deleting recent sent receipts', async () => {
    const storage = memoryStorage()
    let now = new Date(2026, 11, 31, 23, 59).getTime()
    const service = runtime(storage, async () => ({ success: true }), undefined, () => now)
    await service.enqueue(payload('yesterday'))
    await service.requestFlush(false)
    const before = storage.current()
    now += 2 * 60 * 1_000
    await service.requestFlush(false)
    const snapshot = storage.current()
    expect(snapshot.stats.todayExtracted).toBe(0)
    expect(snapshot.stats.totalItems).toBe(1)
    expect(snapshot.outbox).toEqual(before.outbox)
    expect(snapshot.syncState).toEqual(before.syncState)
  })

  test('migrates undated stats by local creation time, regardless of sync status', async () => {
    const storage = memoryStorage()
    const now = new Date(2026, 4, 2, 0, 5).getTime()
    const service = runtime(storage, async () => ({ success: true }), undefined, () => now)
    const seed = await service.enqueue(payload('pending'))
    const outbox: OutboxItem[] = [
      seed,
      { ...seed, id: 'failed', status: 'failed' },
      { ...seed, id: 'sent', status: 'sent' },
      { ...seed, id: 'old', status: 'sent', createdAt: now - 10 * 60 * 1_000 },
    ]
    await storage.save({ stats: { totalItems: 9, todayExtracted: 12 }, outbox, syncState: {} })
    await service.initialize()
    await service.initialize()
    const snapshot = storage.current()
    expect(snapshot.stats.todayExtracted).toBe(3)
    expect(snapshot.stats.totalItems).toBe(9)
    expect(snapshot.outbox).toEqual(outbox)
  })

  test('keeps a full legacy store usable and restores the date when space returns', async () => {
    for (const message of ['Resource::kQuotaBytes quota exceeded', 'QUOTA_BYTES quota exceeded']) {
      const storage = memoryStorage()
      const service = runtime(storage, async () => ({ success: true }))
      const save = storage.save
      let writes = 0
      storage.save = async (snapshot) => {
        writes += 1
        if (snapshot.stats.todayDate) throw new Error(message)
        await save(snapshot)
      }
      await service.initialize()
      await service.requestFlush(false)
      expect(writes).toBe(2)
      await service.enqueue(payload('offline'))
      await service.requestFlush(false)
      await service.initialize()
      const { stats, outbox } = storage.current()
      expect(stats).toEqual({ todayExtracted: 1, totalItems: 1 })
      expect(outbox[0]?.status).toBe('sent')
      storage.save = save
      await service.initialize()
      expect(storage.current().stats).toEqual({ ...stats, todayDate: new Date(10_000).toDateString() })
    }
  })

  test('does not retry other errors or discard a date needed for expired receipts', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async () => ({ success: true }))
    await service.enqueue(payload('saved'))
    const save = storage.save
    for (const [message, expired] of [
      ['storage unavailable', false],
      ['Resource::kQuotaBytesPerItem quota exceeded', false],
      ['Resource::kQuotaBytes quota exceeded', true],
    ] as const) {
      const before = storage.current()
      if (expired) before.stats.todayExtracted += 1
      await save(before)
      const error = new Error(message)
      let calls = 0
      storage.save = async () => {
        calls += 1
        throw error
      }
      let failure: unknown
      try {
        await service.enqueue(payload('new'))
      } catch (cause) {
        failure = cause
      }
      expect(failure).toBe(error)
      expect(calls).toBe(1)
      expect(storage.current()).toEqual(before)
    }
  })

  test('reclaims expired sent payloads before a storage-limited capture', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async () => ({ success: true, conversationId: 'accepted' }))
    await service.enqueue(payload('old'))
    await service.requestFlush(false)
    const persisted = storage.current()
    persisted.outbox[0]!.updatedAt -= 24 * 60 * 60 * 1_000 + 1
    await storage.save(persisted)

    const save = storage.save
    storage.save = async (snapshot) => {
      if (snapshot.outbox.length > 1) throw new Error('storage full')
      await save(snapshot)
    }
    const item = await service.enqueue(payload('new'))
    const snapshot = storage.current()
    expect(snapshot.outbox).toEqual([item])
    expect(snapshot.stats.totalItems).toBe(1)
    expect(snapshot.stats.todayExtracted).toBe(2)
    expect(snapshot.syncState).toEqual(persisted.syncState)
  })

  test('an idle flush prunes only expired sent rows and avoids no-op writes', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async () => ({ success: true }))
    const seed = await service.enqueue(payload('seed'))
    const cutoff = seed.updatedAt - 24 * 60 * 60 * 1_000
    const waiting: OutboxItem[] = [
      { ...seed, id: 'fresh', status: 'sent', updatedAt: cutoff },
      { ...seed, id: 'pending', updatedAt: cutoff - 1, nextAttemptAt: 20_000 },
      { ...seed, id: 'failed', status: 'failed', updatedAt: cutoff - 1, nextAttemptAt: 20_000 },
      { ...seed, id: 'active', status: 'syncing', syncLeaseId: 'lease' },
    ]
    const before = storage.current()
    await storage.save({
      ...before,
      outbox: [{ ...seed, id: 'expired', status: 'sent', updatedAt: cutoff - 1 }, ...waiting],
    })
    let writes = 0
    const save = storage.save
    storage.save = async (snapshot) => {
      writes += 1
      await save(snapshot)
    }
    await service.requestFlush(false)
    await service.requestFlush(false)
    expect(storage.current()).toEqual({ ...before, outbox: waiting })
    expect(writes).toBe(1)
  })

  test('preserves an enqueue while an older upload is paused and counts success once', async () => {
    const storage = memoryStorage()
    const uploadStarted = deferred<void>()
    const releaseUpload = deferred<void>()
    const service = runtime(storage, async () => {
      uploadStarted.resolve()
      await releaseUpload.promise
      return { success: true, conversationId: 'remote-1' }
    })

    const first = await service.enqueue(payload('first'))
    const flushing = service.requestFlush(false)
    await uploadStarted.promise
    const second = await service.enqueue(payload('second'))

    let snapshot = storage.current()
    expect(snapshot.outbox.map((item) => item.id)).toEqual([first.id, second.id])
    expect(snapshot.outbox[0]?.status).toBe('syncing')
    expect(snapshot.outbox[1]?.status).toBe('pending')

    releaseUpload.resolve()
    await flushing
    snapshot = storage.current()
    expect(snapshot.outbox.map((item) => item.id)).toEqual([first.id, second.id])
    expect(snapshot.outbox.map((item) => item.status)).toEqual(['sent', 'pending'])
    expect(snapshot.stats.totalItems).toBe(1)
    expect(snapshot.stats.todayExtracted).toBe(2)
  })

  test('stale lease result cannot change status or double-count success', async () => {
    const storage = memoryStorage()
    const oldUploadStarted = deferred<void>()
    const releaseOldUpload = deferred<void>()
    const oldWorker = runtime(storage, async () => {
      oldUploadStarted.resolve()
      await releaseOldUpload.promise
      return { success: true, conversationId: 'remote-old' }
    })
    await oldWorker.enqueue(payload('first'))
    const oldFlush = oldWorker.requestFlush(false)
    await oldUploadStarted.promise

    const persisted = storage.current()
    persisted.outbox[0]!.updatedAt = -60_001
    await storage.save(persisted)
    const newWorker = runtime(storage, async () => ({ success: true, conversationId: 'remote-new' }))
    await newWorker.initialize()
    await newWorker.requestFlush(false)

    releaseOldUpload.resolve()
    await oldFlush
    const snapshot = storage.current()
    expect(snapshot.outbox[0]?.remoteConversationId).toBe('remote-new')
    expect(snapshot.stats.totalItems).toBe(1)
  })

  test('coalesces many normal flush requests into one trailing pass', async () => {
    const storage = memoryStorage()
    const firstUploadStarted = deferred<void>()
    const releaseFirstUpload = deferred<void>()
    const counters = { uploadCalls: 0 }
    const service = runtime(
      storage,
      async (item) => {
        if (item.payload.content === 'first') {
          firstUploadStarted.resolve()
          await releaseFirstUpload.promise
        }
        return { success: true }
      },
      counters,
    )

    await service.enqueue(payload('first'))
    const firstFlush = service.requestFlush(false)
    await firstUploadStarted.promise
    await service.enqueue(payload('second'))
    const requests = Array.from({ length: 20 }, () => service.requestFlush(false))
    releaseFirstUpload.resolve()
    await Promise.all([firstFlush, ...requests])

    expect(counters.uploadCalls).toBe(2)
    expect(storage.loads).toBe(8)
    expect(storage.current().outbox.map((item) => item.status)).toEqual(['sent', 'sent'])
  })

  test('keeps force flush ordered behind an active normal flush without duplicate upload', async () => {
    const storage = memoryStorage()
    const uploadStarted = deferred<void>()
    const releaseUpload = deferred<void>()
    const counters = { uploadCalls: 0 }
    const service = runtime(
      storage,
      async () => {
        uploadStarted.resolve()
        await releaseUpload.promise
        return { success: true }
      },
      counters,
    )

    await service.enqueue(payload('first'))
    const normal = service.requestFlush(false)
    await uploadStarted.promise
    const forced = service.requestFlush(true)
    releaseUpload.resolve()
    await Promise.all([normal, forced])

    expect(counters.uploadCalls).toBe(1)
    expect(storage.current().outbox[0]?.status).toBe('sent')
  })

  test('persists capture without contacting a slow or unavailable service', async () => {
    const storage = memoryStorage()
    const counters = { uploadCalls: 0 }
    const service = runtime(storage, () => new Promise(() => {}), counters)
    const captured = await service.enqueue(payload('offline'))
    expect(storage.current().outbox[0]?.id).toBe(captured.id)
    expect(storage.current().outbox[0]?.status).toBe('pending')
    expect(counters.uploadCalls).toBe(0)
  })

  test('a timed-out upload releases the queue and its late receipt cannot overwrite a retry', async () => {
    const storage = memoryStorage()
    const late = deferred<CloudUploadResult>()
    let calls = 0
    let signal: AbortSignal | undefined
    const service = new OutboxRuntime({
      storage,
      async upload(_item, currentSignal) {
        calls += 1
        if (calls === 1) { signal = currentSignal; return late.promise }
        return { success: true, conversationId: 'accepted', jobId: 'job-1', status: 'queued' }
      },
      uploadTimeoutMs: 5,
      retryBaseDelayMs: 1_000,
      retryMaxDelayMs: 10_000,
      syncingRecoveryStaleMs: 60_000,
    })
    const item = await service.enqueue(payload('first'))
    const normal = service.requestFlush(false)
    const forced = service.requestFlush(true)
    await Promise.all([normal, forced])
    expect(signal?.aborted).toBe(true)
    expect(calls).toBe(2)
    late.resolve({ success: true, conversationId: 'obsolete' })
    await Promise.resolve()
    const snapshot = storage.current()
    expect(snapshot.outbox[0]?.idempotencyKey).toBe(item.idempotencyKey)
    expect(snapshot.outbox[0]?.remoteConversationId).toBe('accepted')
    expect(snapshot.outbox[0]?.syncLeaseId).toBeUndefined()
    expect(snapshot.outbox[0]?.remoteStatus).toBe('queued')
    expect(snapshot.syncState.lastAcceptedJobId).toBe('job-1')
    expect(snapshot.stats.totalItems).toBe(1)
  })

  test('a thrown upload failure is persisted and does not strand the following item', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async (item) => {
      if (item.payload.content === 'first') throw new Error('network failed')
      return { success: true, conversationId: 'second' }
    })
    await service.enqueue(payload('first'))
    await service.enqueue(payload('second'))
    await service.requestFlush(false)
    const snapshot = storage.current()
    expect(snapshot.outbox.map((item) => item.status)).toEqual(['failed', 'sent'])
    expect(snapshot.outbox[0]?.syncLeaseId).toBeUndefined()
    expect(snapshot.outbox[0]?.lastError).toBe('network failed')
  })

  test('a flush requested at any completion boundary waits for its own trailing scan', async () => {
    for (let gap = 0; gap < 14; gap++) {
      const storage = memoryStorage({
        stats: { totalItems: 0, todayExtracted: 0, todayDate: new Date(10_000).toDateString() },
      })
      const load = storage.load
      const started = deferred<void>()
      const releaseFirst = deferred<void>()
      const releaseSecond = deferred<void>()
      let reads = 0
      storage.load = async () => {
        if (++reads === 1) {
          started.resolve()
          await releaseFirst.promise
        } else if (reads === 2) {
          await releaseSecond.promise
        }
        return load()
      }
      const service = runtime(storage, async () => ({ success: true }))
      const first = service.requestFlush(false)
      await started.promise
      releaseFirst.resolve()
      // Sweep the microtask boundaries surrounding the last pass's completion.
      for (let step = 0; step < gap; step++) await Promise.resolve()
      const second = service.requestFlush(false)
      let settled = false
      const observed = second.then(() => { settled = true })
      try {
        await new Promise<void>(resolve => setTimeout(resolve, 0))
        expect({ gap, reads, settled }).toEqual({ gap, reads: 2, settled: false })
      } finally {
        releaseSecond.resolve()
        await Promise.all([first, observed])
      }
      expect(settled).toBe(true)
    }
  })

  test('a failed coalesced scan rejects without starting a detached retry', async () => {
    const storage = memoryStorage()
    const service = runtime(storage, async () => ({ success: true }))
    await service.enqueue(payload('waiting'))
    const load = storage.load
    const started = deferred<void>()
    const release = deferred<void>()
    const failure = new Error('storage unavailable')
    let reads = 0
    storage.load = async () => {
      if (++reads === 1) {
        started.resolve()
        await release.promise
        throw failure
      }
      return load()
    }
    const first = service.requestFlush(false)
    await started.promise
    const second = service.requestFlush(false)
    const outcomes = Promise.allSettled([first, second])
    release.resolve()
    expect(await outcomes).toEqual([
      { status: 'rejected', reason: failure }, { status: 'rejected', reason: failure },
    ])
    await new Promise<void>(resolve => setTimeout(resolve, 0))
    expect(reads).toBe(1)
    expect(storage.current().outbox[0]?.status).toBe('pending')

    await service.requestFlush(false)
    expect(storage.current().outbox[0]?.status).toBe('sent')
    expect(storage.current().stats.totalItems).toBe(1)
  })
})
