import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test, vi } from 'vitest'
import App from './App'
import type { Item } from './lib/api/types'
import { useStore } from './lib/store'

vi.mock('./lib/api/client', () => ({
  getApiClient: () => ({
    getCapabilities: () => ({ auth: { supportsBearerToken: false } }),
    getAuthToken: () => '',
    getAuthTokenError: () => null,
  }),
}))

// Server rendering normally reads Zustand's initial snapshot. Read the current
// one instead so we can check both views after running the real store actions.
vi.mock('./lib/store', async (importOriginal) => {
  const { useStore } = await importOriginal<typeof import('./lib/store')>()
  return { useStore: Object.assign(() => useStore.getState(), useStore) }
})

const target: Item = {
  id: 'b', item_type: 'knowledge', title: 'B', content: 'Selected body',
  summary: '', tags: [], created_at: '2026-01-01T00:00:00Z',
}
const discussion = (html: string) => html.match(/<section[^>]*aria-label="Commit 决定来源"[^>]*>/)?.[0]

test.each([false, true])('a pick shows the item and hides rather than removes the discussion (same row: %s)', (same) => {
  const { selectItem, setView } = useStore.getState()
  selectItem(same ? target : { ...target, id: 'a', title: 'A' })
  setView('commit')
  const before = renderToStaticMarkup(<App />)
  expect(discussion(before)).toBeDefined()
  expect(discussion(before)).not.toContain('hidden')
  expect(before).not.toContain('Selected body')

  selectItem(target)
  const after = renderToStaticMarkup(<App />)
  expect(after).toContain('Selected body')
  expect(discussion(after)).toContain('hidden')

  setView('commit')
  selectItem(null)
  expect(useStore.getState().view).toBe('commit')
  expect(discussion(renderToStaticMarkup(<App />))).not.toContain('hidden')
})
