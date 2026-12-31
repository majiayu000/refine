import { beforeEach, describe, expect, test } from 'bun:test'

import {
  checkCloudHealth,
  fetchCloudTotalItems,
  fetchQuotaStatus,
  fetchRecommendations,
  trackEvent,
  uploadConversation,
} from './api'
import { API_TOKEN_STORAGE_KEY } from './config'
import type { OutboxItem } from './types'

interface FetchCall {
  url: string
  authorization: string | null
}

let token = ''
let storageGate: Promise<void> | null = null
let calls: FetchCall[] = []

function json(data: unknown): Response {
  return new Response(JSON.stringify(data), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  })
}

beforeEach(() => {
  token = ''
  storageGate = null
  calls = []
  process.env.PLASMO_PUBLIC_REFINE_API_BASE = 'http://refine.test'
  ;(globalThis as typeof globalThis & { chrome: typeof chrome }).chrome = {
    storage: {
      local: {
        get: async (key: string) => {
          if (storageGate) await storageGate
          return { [key]: key === API_TOKEN_STORAGE_KEY ? token : undefined }
        },
      },
    },
  } as unknown as typeof chrome

  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    calls.push({
      url,
      authorization: new Headers(init?.headers).get('Authorization'),
    })
    if (url.endsWith('/health')) return json({ success: true })
    if (url.includes('/v1/conversations')) return json({ success: true, conversation_id: 'c1' })
    if (url.includes('/v1/items')) return json({ success: true, total: 4 })
    if (url.includes('/v1/recommendations')) {
      return json({ success: true, triggered: true, query: 'q', items: [] })
    }
    if (url.includes('/v1/quota')) {
      return json({ success: true, limit: null, used: 1, remaining: null, exceeded: false })
    }
    if (url.includes('/v1/events')) return json({ success: true })
    return json({ success: false })
  }) as typeof fetch
})

const outboxItem: OutboxItem = {
  id: 'outbox-1',
  idempotencyKey: 'key-1',
  payload: {
    content: 'conversation',
    url: 'https://example.test/chat',
    source: 'chatgpt',
    capturedAt: 1,
  },
  status: 'pending',
  attemptCount: 0,
  nextAttemptAt: 0,
  createdAt: 1,
  updatedAt: 1,
}

describe('extension protected request headers', () => {
  test('health is public while every protected endpoint receives the current token', async () => {
    token = 'first-token'
    await checkCloudHealth()
    await uploadConversation(outboxItem)
    await fetchCloudTotalItems()
    await fetchRecommendations('query')
    await fetchQuotaStatus()
    await trackEvent({ event_name: 'test' })

    expect(calls[0]).toEqual({ url: 'http://refine.test/health', authorization: null })
    expect(calls.slice(1)).toHaveLength(5)
    expect(calls.slice(1).every((call) => call.authorization === 'Bearer first-token')).toBe(true)

    token = 'rotated-token'
    await fetchCloudTotalItems()
    expect(calls.at(-1)?.authorization).toBe('Bearer rotated-token')

    token = '  '
    await fetchCloudTotalItems()
    expect(calls.at(-1)?.authorization).toBeNull()
  })

  test('awaits extension-local storage before starting a protected fetch', async () => {
    token = 'delayed-token'
    let release!: () => void
    storageGate = new Promise<void>((resolve) => {
      release = resolve
    })

    const pending = fetchCloudTotalItems()
    await Promise.resolve()
    expect(calls).toHaveLength(0)
    release()
    await pending
    expect(calls[0]?.authorization).toBe('Bearer delayed-token')
  })
})

describe('durable service receipts and deadlines', () => {
  test('preserves service acceptance and job identity without claiming extraction completion', async () => {
    globalThis.fetch = (async () => json({ success: true, conversation_id: 'c1', job_id: 'j1', status: 'queued' })) as unknown as typeof fetch
    await expect(uploadConversation(outboxItem)).resolves.toEqual({
      success: true, conversationId: 'c1', jobId: 'j1', status: 'queued',
    })
    globalThis.fetch = (async () => json({ success: true })) as unknown as typeof fetch
    const invalid = await uploadConversation(outboxItem)
    expect(invalid.success).toBe(false)
    expect(invalid.message).toContain('回执')
  })

  test('times out a server that never sends headers and aborts the request', async () => {
    let signal: AbortSignal | undefined
    globalThis.fetch = (async (_input: RequestInfo | URL, init?: RequestInit) => {
      signal = init?.signal as AbortSignal
      return new Promise<Response>(() => {})
    }) as typeof fetch
    const result = await uploadConversation(outboxItem, { timeoutMs: 5 })
    expect(result.success).toBe(false)
    expect(result.message).toContain('超时')
    expect(signal?.aborted).toBe(true)
  })

  test('also bounds response body and credential reads', async () => {
    globalThis.fetch = (async () => new Response(new ReadableStream({ start() {} }))) as unknown as typeof fetch
    await expect(fetchQuotaStatus({ timeoutMs: 5 })).resolves.toBeNull()
    storageGate = new Promise<void>(() => {})
    await expect(fetchQuotaStatus({ timeoutMs: 5 })).resolves.toBeNull()
  })
})

describe('quota response contract', () => {
  test('preserves measured counts and explicit unlimited values', async () => {
    for (const fields of [
      { limit: 5, used: 0, remaining: 5 },
      { limit: 5, used: 5, remaining: 0 },
      { limit: null, used: 2, remaining: null },
    ]) {
      const payload = { success: true, exceeded: fields.remaining === 0, ...fields }
      globalThis.fetch = (async () => json(payload)) as unknown as typeof fetch
      await expect(fetchQuotaStatus()).resolves.toEqual(payload)
    }
  })

  test('does not report an unknown or malformed quota as unlimited', async () => {
    const valid = { limit: 5, used: 2, remaining: 3 }
    for (const fields of [
      { used: 2, remaining: 3 }, { ...valid, limit: '5' },
      { limit: 5, used: 2 }, { ...valid, remaining: '3' },
      { ...valid, used: -1 }, { ...valid, limit: 1.5 },
      { ...valid, remaining: Number.MAX_SAFE_INTEGER + 1 },
    ]) {
      globalThis.fetch = (async () => json({ success: true, exceeded: false, ...fields })) as unknown as typeof fetch
      await expect(fetchQuotaStatus()).resolves.toBeNull()
    }
  })
})

describe('recommendation response rows', () => {
  const row = {
    id: 'r1', item_type: 'knowledge', title: 'Title', summary: '', content: 'Text',
    tags: ['fixture'], match_strategy: 'keyword_match', score: 0.5,
  }
  const payload = { triggered: true, query: 'fixture query', items: [row] }

  test('keeps valid direct and wrapped responses including empty lists', async () => {
    for (const data of [payload, { ...payload, items: [] }]) {
      for (const body of [data, { success: true, data }]) {
        globalThis.fetch = (async () => json(body)) as unknown as typeof fetch
        await expect(fetchRecommendations(payload.query)).resolves.toEqual(data)
      }
    }
  })

  test('rejects the whole response when a row cannot be rendered or reused', async () => {
    for (const bad of [
      null, { ...row, id: null }, { ...row, item_type: [] }, { ...row, title: {} },
      { ...row, summary: null }, { ...row, content: {} }, { ...row, match_strategy: {} },
      { ...row, score: '0.5' }, { ...row, tags: undefined }, { ...row, tags: 'tag' },
      { ...row, tags: [{}] },
    ]) {
      const data = { ...payload, items: [row, bad] }
      for (const body of [data, { success: true, data }]) {
        globalThis.fetch = (async () => json(body)) as unknown as typeof fetch
        await expect(fetchRecommendations(payload.query)).resolves.toBeNull()
      }
    }
  })
})
