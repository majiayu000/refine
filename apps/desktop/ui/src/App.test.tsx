import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import App from './App'
import { Spotlight } from './components/Spotlight'
import type { Item } from './lib/api/types'
import { useStore } from './lib/store'

const getItems = vi.hoisted(() => vi.fn())
vi.mock('./lib/api/client', () => ({
  getApiClient: () => ({
    getCapabilities: () => ({ auth: { supportsBearerToken: false } }),
    getAuthToken: () => '',
    getAuthTokenError: () => null,
    getItems,
    deleteItem: async () => true,
  }),
}))

// Server rendering normally reads Zustand's initial snapshot. Read the current
// one instead so we can check both views after running the real store actions.
vi.mock('./lib/store', async (importOriginal) => {
  const { useStore } = await importOriginal<typeof import('./lib/store')>()
  return { useStore: Object.assign(() => useStore.getState(), useStore) }
})

const initial = useStore.getState()
beforeEach(() => {
  useStore.setState(initial, true)
  getItems.mockReset()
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

test('only a successful empty response shows the empty library', async () => {
  const { loadItems } = useStore.getState()
  expect(renderToStaticMarkup(<App />)).not.toContain('知识库还是空的')
  getItems.mockRejectedValueOnce(new Error('fixture/private-path'))
    .mockResolvedValueOnce({ items: [], total: 0, nextCursor: null })

  const pending = loadItems()
  expect(renderToStaticMarkup(<App />)).toContain('正在加载知识资产')
  expect(await pending).toBe(false)
  const failed = renderToStaticMarkup(<App />)
  expect(failed).toContain('role="alert"')
  expect(failed).toContain('知识列表加载失败')
  expect(failed).toContain('重新加载')
  expect(failed).not.toContain('private-path')
  expect(failed).not.toContain('知识库还是空的')
  expect(getItems).toHaveBeenCalledOnce()

  expect(await loadItems()).toBe(true)
  const empty = renderToStaticMarkup(<App />)
  expect(empty).toContain('知识库还是空的')
  expect(empty).not.toContain('重新加载')
})

test('a failed refresh keeps the last rows and selection without appending to a stale page', async () => {
  const { loadItems, loadMoreItems, selectItem } = useStore.getState()
  getItems.mockResolvedValueOnce({ items: [target], total: 2, nextCursor: 1 })
    .mockRejectedValueOnce(new Error('offline'))
  await loadItems()
  selectItem(target)
  expect(await loadItems()).toBe(false)
  const html = renderToStaticMarkup(<App />)
  expect(html).toContain('列表可能不是最新的')
  expect(html).toContain('Selected body')
  expect(html).not.toContain('加载更多')
  expect(useStore.getState()).toMatchObject({ items: [target], totalItems: 2, nextCursor: 1 })
  await loadMoreItems()
  expect(getItems).toHaveBeenCalledTimes(2)
})

test('a deletion warning owns the refresh button until dismissed', async () => {
  const { deleteItem, clearDeleteFeedback } = useStore.getState()
  useStore.setState({ items: [target], totalItems: 1 })
  getItems.mockRejectedValueOnce(new Error('offline'))
  await deleteItem(target.id)
  const warning = renderToStaticMarkup(<App />)
  expect(warning).toContain('刷新列表')
  expect(warning).not.toContain('重新加载')
  expect(warning).not.toContain('知识库还是空的')
  clearDeleteFeedback()
  expect(renderToStaticMarkup(<App />)).toContain('重新加载')
})

test('a fresh first page removes the stale retry but keeps the deletion receipt', async () => {
  const { deleteItem, loadItems } = useStore.getState()
  const other = { ...target, id: 'c', title: 'Remaining item' }
  useStore.setState({ items: [target, other], totalItems: 2 })
  getItems.mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValueOnce({ items: [other], total: 1, nextCursor: null })
  await deleteItem(target.id)
  expect(renderToStaticMarkup(<App />)).toContain('刷新列表')
  await loadItems()
  const html = renderToStaticMarkup(<App />)
  expect(html).toContain('知识已删除')
  expect(html).toContain('已全部加载')
  expect(html).not.toContain('列表刷新未完成')
  expect(html).not.toContain('刷新列表')
})

test('a failed next page keeps the list usable and retries only that cursor', async () => {
  const { loadItems, loadMoreItems, selectItem } = useStore.getState()
  const next = { ...target, id: 'c', title: 'Next item' }
  getItems.mockResolvedValueOnce({ items: [target], total: 2, nextCursor: 1 })
    .mockRejectedValueOnce(new Error('fixture/private-path'))
    .mockResolvedValueOnce({ items: [next], total: 2, nextCursor: null })

  await loadItems()
  selectItem(target)
  await loadMoreItems()
  const failed = renderToStaticMarkup(<App />)
  expect(failed).toContain('role="alert"')
  expect(failed).toContain('下一页加载失败')
  expect(failed).toContain('重试加载下一页')
  expect(failed).toContain('Selected body')
  expect(failed).not.toContain('private-path')
  expect(failed).not.toContain('重新加载')
  expect(useStore.getState()).toMatchObject({ listStatus: 'ready', items: [target], totalItems: 2, nextCursor: 1 })
  expect(getItems).toHaveBeenCalledTimes(2)

  const retry = loadMoreItems()
  expect(renderToStaticMarkup(<App />)).not.toContain('下一页加载失败')
  await retry
  expect(getItems.mock.calls.map(([params]) => params.cursor)).toEqual([0, 1, 1])
  expect(useStore.getState().items).toEqual([target, next])
  const done = renderToStaticMarkup(<App />)
  expect(done).toContain('已全部加载')
  expect(done).not.toContain('重试加载下一页')
})

const renderSpotlight = () => renderToStaticMarkup(<Spotlight isOpen onClose={() => {}} />)

test('a blank Spotlight distinguishes a pending list, a failure and a confirmed empty page', async () => {
  const { loadItems } = useStore.getState()
  expect(renderSpotlight()).toContain('最近条目尚未加载')
  getItems.mockRejectedValueOnce(new Error('fixture/private-path'))
    .mockResolvedValueOnce({ items: [], total: 0, nextCursor: null })

  const pending = loadItems()
  expect(renderSpotlight()).toContain('正在加载最近条目')
  await pending
  const failed = renderSpotlight()
  expect(failed).toContain('最近条目加载失败')
  expect(failed).not.toContain('private-path')
  expect(failed).not.toContain('重新搜索')
  expect(failed).not.toContain('没有找到匹配结果')

  const retry = loadItems()
  expect(renderSpotlight()).toContain('正在加载最近条目')
  await retry
  const empty = renderSpotlight()
  expect(empty).toContain('暂无最近条目')
  expect(empty).not.toContain('没有找到匹配结果')
  expect(getItems).toHaveBeenCalledTimes(2)
})

test('a failed refresh marks the first six recent rows as stale until recovery', async () => {
  const { loadItems } = useStore.getState()
  const items = Array.from({ length: 7 }, (_, i) => ({ ...target, id: String(i), title: 'Recent-' + i }))
  useStore.setState({ items, listStatus: 'ready' })
  getItems.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce({ items: [target], total: 1, nextCursor: null })
  const pending = loadItems()
  const loading = renderSpotlight()
  expect(loading).toContain('正在刷新最近条目')
  expect(loading).toContain('Recent-5')
  expect(loading).not.toContain('Recent-6')
  await pending
  const stale = renderSpotlight()
  expect(stale).toContain('最近条目可能不是最新的')
  expect(stale).toContain('Recent-0')
  expect(stale).not.toContain('搜索结果')

  await loadItems()
  const fresh = renderSpotlight()
  expect(fresh).toContain('最近条目')
  expect(fresh).not.toContain('Recent-0')
  expect(fresh).not.toContain('刷新失败')
})

test('retrying a failed refresh updates the selected detail alongside the sidebar', async () => {
  const { loadItems, selectItem } = useStore.getState()
  const updated = { ...target, title: 'Revised title', content: 'Revised body' }
  getItems.mockResolvedValueOnce({ items: [target], total: 1, nextCursor: null })
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValueOnce({ items: [updated], total: 1, nextCursor: null })

  await loadItems()
  selectItem(target)
  expect(await loadItems()).toBe(false)
  expect(renderToStaticMarkup(<App />)).toContain('Selected body')
  expect(await loadItems()).toBe(true)
  const html = renderToStaticMarkup(<App />)
  expect(html.match(/Revised title/g)).toHaveLength(2)
  expect(html).toContain('Revised body')
  expect(html).not.toContain('Selected body')
  expect(getItems).toHaveBeenCalledTimes(3)
})
