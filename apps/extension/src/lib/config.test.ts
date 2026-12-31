import { beforeEach, describe, expect, test } from 'bun:test'

import {
  API_TOKEN_STORAGE_KEY,
  discoverCloudApiBase,
  readApiToken,
  setApiToken,
} from './config'

let storage: Record<string, unknown>

beforeEach(() => {
  storage = {}
  ;(globalThis as typeof globalThis & { chrome: typeof chrome }).chrome = {
    storage: {
      local: {
        get: async (key: string) => ({ [key]: storage[key] }),
        set: async (values: Record<string, unknown>) => {
          Object.assign(storage, values)
        },
        remove: async (key: string) => {
          delete storage[key]
        },
      },
    },
  } as unknown as typeof chrome
})

describe('extension API token storage', () => {
  test('stores trimmed tokens and removes blank values', async () => {
    await expect(setApiToken('  secret-token  ')).resolves.toBe(true)
    expect(storage[API_TOKEN_STORAGE_KEY]).toBe('secret-token')
    await expect(readApiToken()).resolves.toBe('secret-token')

    await expect(setApiToken('   ')).resolves.toBe(false)
    expect(storage[API_TOKEN_STORAGE_KEY]).toBeUndefined()
    await expect(readApiToken()).resolves.toBe('')
  })

  test('rejects tokens that Web Headers cannot encode', async () => {
    await expect(setApiToken('中文-token')).rejects.toThrow('visible ASCII')
    expect(storage[API_TOKEN_STORAGE_KEY]).toBeUndefined()
  })

  test('discovery health probes never attach Authorization', async () => {
    const previousBase = process.env.PLASMO_PUBLIC_REFINE_API_BASE
    delete process.env.PLASMO_PUBLIC_REFINE_API_BASE
    const previousFetch = globalThis.fetch
    const calls: Array<RequestInit | undefined> = []
    globalThis.fetch = (async (_input: RequestInfo | URL, init?: RequestInit) => {
      calls.push(init)
      return new Response('Refine cloud API', { status: 200 })
    }) as typeof fetch

    try {
      await expect(discoverCloudApiBase()).resolves.toBe('http://localhost:21567')
      expect(calls).toHaveLength(1)
      expect(new Headers(calls[0]?.headers).has('Authorization')).toBe(false)
    } finally {
      globalThis.fetch = previousFetch
      if (previousBase === undefined) {
        delete process.env.PLASMO_PUBLIC_REFINE_API_BASE
      } else {
        process.env.PLASMO_PUBLIC_REFINE_API_BASE = previousBase
      }
    }
  })
})

// Check the storage boundary as well as the live probe path. All fetches
// below are mocked; no real local server or API token is needed.
describe('extension API discovery cache', () => {
  const now = 1_000_000
  const cases = [
    { name: 'fresh discovered port', entry: { port: 21570, ts: now - 1 }, cached: 21570 },
    { name: 'last millisecond of TTL', entry: { port: 21569, ts: now - 299_999 }, cached: 21569 },
    { name: 'expired cache', entry: { port: 21570, ts: now - 300_000 } },
    { name: 'clock rollback', entry: { port: 21570, ts: now + 1 } },
    { name: 'out-of-range cached port', entry: { port: 21800, ts: now } },
    { name: 'string port', entry: { port: '21570', ts: now } },
    { name: 'missing port', entry: { ts: now } },
    { name: 'string timestamp', entry: { port: 21570, ts: String(now) } },
    { name: 'nonfinite timestamp', entry: { port: 21570, ts: Infinity } },
    { name: 'absent timestamp', entry: { port: 21570 } },
  ]
  for (const { name, entry, cached } of cases) {
    test(name, async () => {
      const previousBase = process.env.PLASMO_PUBLIC_REFINE_API_BASE
      const previousFetch = globalThis.fetch
      const previousNow = Date.now
      delete process.env.PLASMO_PUBLIC_REFINE_API_BASE
      Date.now = () => now
      storage.refine_server_port = entry
      const probes: string[] = []
      globalThis.fetch = (async (input: RequestInfo | URL) => {
        probes.push(String(input))
        return new Response('Refine cloud API', { status: 200 })
      }) as typeof fetch

      try {
        await expect(discoverCloudApiBase()).resolves.toBe(`http://localhost:${cached ?? 21567}`)
        expect(probes).toEqual(cached === undefined ? ['http://localhost:21567/health'] : [])
        expect(storage.refine_server_port).toEqual(cached === undefined ? { port: 21567, ts: now } : entry)
      } finally {
        Date.now = previousNow
        globalThis.fetch = previousFetch
        if (previousBase === undefined) delete process.env.PLASMO_PUBLIC_REFINE_API_BASE
        else process.env.PLASMO_PUBLIC_REFINE_API_BASE = previousBase
      }
    })
  }
})
