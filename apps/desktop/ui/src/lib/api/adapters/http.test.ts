import { beforeEach, describe, expect, test, vi } from 'vitest'

import { createHttpAdapter } from './http'

let storedToken = ''
let getItemMock: ReturnType<typeof vi.fn>
let setItemMock: ReturnType<typeof vi.fn>
let fetchMock: ReturnType<typeof vi.fn>

beforeEach(() => {
  storedToken = ''
  setItemMock = vi.fn((_key: string, value: string) => {
    storedToken = value
  })
  getItemMock = vi.fn(() => storedToken || null)
  const localStorage = {
    getItem: getItemMock,
    setItem: setItemMock,
    removeItem: vi.fn(() => {
      storedToken = ''
    }),
  }
  Object.defineProperty(globalThis, 'window', {
    value: { localStorage },
    configurable: true,
    writable: true,
  })
  fetchMock = vi.fn(async () =>
    new Response(JSON.stringify({ success: true, items: [], total: 0, next_cursor: null }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    })
  )
  globalThis.fetch = fetchMock as typeof fetch
  createHttpAdapter().setAuthToken('')
})

describe('HTTP adapter bearer token', () => {
  test('attaches a configured token and removes it after clear', async () => {
    const adapter = createHttpAdapter()
    adapter.setAuthToken('  desktop-token  ')
    await adapter.getItems()

    const firstInit = fetchMock.mock.calls[0]?.[1] as RequestInit | undefined
    expect(new Headers(firstInit?.headers).get('Authorization')).toBe('Bearer desktop-token')
    expect(storedToken).toBe('desktop-token')

    adapter.setAuthToken('')
    await adapter.getItems()
    const secondInit = fetchMock.mock.calls[1]?.[1] as RequestInit | undefined
    expect(new Headers(secondInit?.headers).has('Authorization')).toBe(false)
    expect(storedToken).toBe('')
  })

  test('surfaces persistence failures and keeps the prior in-memory token', () => {
    const adapter = createHttpAdapter()
    adapter.setAuthToken('working-token')
    setItemMock.mockImplementationOnce(() => {
      throw new Error('storage denied')
    })

    expect(() => adapter.setAuthToken('lost-token')).toThrow('storage denied')
    expect(adapter.getAuthToken()).toBe('working-token')
  })

  test('surfaces restoration failures without crashing adapter creation', () => {
    getItemMock.mockImplementationOnce(() => {
      throw new Error('storage read denied')
    })

    const adapter = createHttpAdapter()
    expect(adapter.getAuthToken()).toBe('')
    expect(adapter.getAuthTokenError()).toContain('storage read denied')
  })

  test('rejects tokens that Web Headers cannot encode', () => {
    const adapter = createHttpAdapter()
    expect(() => adapter.setAuthToken('中文-token')).toThrow('ASCII')
  })
})

describe('HTTP item collections', () => {
  test('rejects malformed item lists and preserves confirmed empty results', async () => {
    const adapter = createHttpAdapter()
    const reads = [() => adapter.getItems(), () => adapter.searchItems('fixture'), () => adapter.getItem('missing')]
    for (const read of reads) {
      for (const body of [{ success: true }, { success: true, items: null }, { success: true, items: {} }]) {
        fetchMock.mockResolvedValueOnce(Response.json(body))
        await expect(read()).rejects.toThrow('知识条目列表')
      }
    }
    await expect(adapter.getItems()).resolves.toMatchObject({ items: [], total: 0 })
    await expect(adapter.searchItems('fixture')).resolves.toMatchObject({ items: [], total: 0 })
    await expect(adapter.getItem('missing')).resolves.toBeNull()
  })
})

describe('HTTP adapter document errors', () => {
  test('returns null only when the document endpoint returns 404', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify({ success: false, message: 'Document not found' }), {
        status: 404,
        headers: { 'Content-Type': 'application/json' },
      })
    )

    await expect(createHttpAdapter().getDocument('missing')).resolves.toBeNull()
  })

  test('surfaces invalid JSON even when the document endpoint returns 404', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response('not json', {
        status: 404,
        headers: { 'Content-Type': 'text/plain' },
      })
    )

    await expect(createHttpAdapter().getDocument('broken-response')).rejects.toThrow(
      'HTTP 404 返回了无效 JSON'
    )
  })

  test('surfaces Remem hydration failures from the server', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify({ success: false, message: 'Remem hydration failed: stale' }), {
        status: 500,
        headers: { 'Content-Type': 'application/json' },
      })
    )

    await expect(createHttpAdapter().getDocument('remem-session')).rejects.toThrow(
      'Remem hydration failed: stale'
    )
  })
})

describe('HTTP deletion receipts', () => {
  test('maps a missing item to false, while surfacing failed or invalid receipts', async () => {
    const adapter = createHttpAdapter()
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: false, message: 'Item not found' }), { status: 404 }))
    await expect(adapter.deleteItem('missing')).resolves.toBe(false)
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: false, message: 'database failed' }), { status: 500 }))
    await expect(adapter.deleteItem('broken')).rejects.toThrow('database failed')
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: true }), { status: 200 }))
    await expect(adapter.deleteItem('unknown')).rejects.toThrow('删除结果')
    fetchMock.mockResolvedValueOnce(new Response('not json', { status: 404 }))
    await expect(adapter.deleteItem('invalid')).rejects.toThrow('无效 JSON')
  })
})

describe('commit context HTTP contract', () => {
  test('encodes source selectors and uses bearer authentication', async () => {
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: true, commits: [], projections: [] }), { status: 200 }))
    const adapter = createHttpAdapter()
    adapter.setAuthToken('synthetic-token')
    expect(await adapter.getCommitContext('/repo with space', 'https://github.com/o/r/pull/1')).toEqual({ commits: [], projections: [] })
    const [url, options] = fetchMock.mock.calls[0]
    const parsed = new URL(url)
    expect(parsed.pathname).toBe('/v1/commit-context')
    expect(parsed.searchParams.get('project')).toBe('/repo with space')
    expect(parsed.searchParams.get('reference')).toBe('https://github.com/o/r/pull/1')
    expect(new Headers(options.headers).get('Authorization')).toBe('Bearer synthetic-token')
  })
  test('keeps failed source lookups visible', async () => {
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: false, message: 'source snapshot drift' }), { status: 500 }))
    await expect(createHttpAdapter().getCommitContext('/repo', 'abcdef1')).rejects.toThrow('source snapshot drift')
  })
})
