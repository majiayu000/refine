import { beforeEach, expect, test, vi } from 'vitest'
import type { Item, ItemListResult, SearchResult } from './api/types'

const api = vi.hoisted(() => ({
  getCapabilities: vi.fn(() => ({})),
  getItems: vi.fn(),
  searchItems: vi.fn(),
  deleteItem: vi.fn(),
}))
vi.mock('./api/client', () => ({ getApiClient: () => api }))

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (error: Error) => void
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail })
  return { promise, resolve, reject }
}
const item = (id: string): Item => ({ id, item_type: 'knowledge', title: id, summary: '', content: '', tags: [], created_at: '2026-01-01T00:00:00Z' })
const A = item('a')
const B = item('b')
const page = (items: Item[], nextCursor: number | null = null): ItemListResult => ({ items, total: items.length, nextCursor })

beforeEach(() => {
  vi.resetAllMocks()
  vi.resetModules()
})

test('a superseded list response cannot replace a newer snapshot', async () => {
  const older = deferred<ItemListResult>()
  const newer = deferred<ItemListResult>()
  api.getItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  const { useStore } = await import('./store')
  const first = useStore.getState().loadItems()
  const second = useStore.getState().loadItems()
  newer.resolve(page([B]))
  expect(await second).toBe(true)
  older.resolve(page([A]))
  expect(await first).toBe(false)
  expect(useStore.getState().items).toEqual([B])
  expect(useStore.getState().isLoading).toBe(false)
})

test.each([false, true])('a late first page cannot change the latest load outcome (failed: %s)', async (failed) => {
  const stale = deferred<ItemListResult>()
  api.getItems.mockReturnValueOnce(stale.promise)
  if (failed) api.getItems.mockRejectedValueOnce(new Error('offline'))
  else api.getItems.mockResolvedValueOnce(page([B]))
  const { useStore } = await import('./store')
  const older = useStore.getState().loadItems()
  expect(await useStore.getState().loadItems()).toBe(!failed)
  if (failed) stale.resolve(page([A]))
  else stale.reject(new Error('obsolete'))
  expect(await older).toBe(false)
  expect(useStore.getState().listStatus).toBe(failed ? 'failed' : 'ready')
  expect(useStore.getState().items).toEqual(failed ? [] : [B])
})

test('an old pagination response cannot append after a list refresh', async () => {
  const older = deferred<ItemListResult>()
  const newer = deferred<ItemListResult>()
  api.getItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  const { useStore } = await import('./store')
  useStore.setState({ items: [A], nextCursor: 1 })
  const more = useStore.getState().loadMoreItems()
  const refresh = useStore.getState().loadItems()
  newer.resolve(page([B]))
  await refresh
  older.resolve(page([item('obsolete')], 2))
  await more
  expect(useStore.getState().items).toEqual([B])
  expect(useStore.getState().nextCursor).toBeNull()
  expect(useStore.getState().isLoadingMore).toBe(false)
})

test('an obsolete page failure cannot stop the new load at the same cursor', async () => {
  const old = deferred<ItemListResult>()
  const current = deferred<ItemListResult>()
  api.getItems.mockReturnValueOnce(old.promise).mockResolvedValueOnce(page([B], 1))
    .mockReturnValueOnce(current.promise)
  const { useStore } = await import('./store')
  useStore.setState({ items: [A], nextCursor: 1, listStatus: 'ready' })
  const older = useStore.getState().loadMoreItems()
  await useStore.getState().loadItems()
  const newer = useStore.getState().loadMoreItems()
  old.reject(new Error('obsolete'))
  await older
  expect(useStore.getState()).toMatchObject({ items: [B], isLoadingMore: true, loadMoreFailed: false })
  current.resolve(page([A]))
  await newer
  expect(useStore.getState().items).toEqual([B, A])
})

test.each(['search', 'clear', 'spotlight'])('%s dismisses current and late pagination errors', async (action) => {
  const late = deferred<ItemListResult>()
  api.getItems.mockRejectedValueOnce(new Error('offline')).mockReturnValueOnce(late.promise)
  api.searchItems.mockResolvedValue({ items: [B], total: 1 })
  const { useStore } = await import('./store')
  useStore.setState({ items: [A], nextCursor: 1, listStatus: 'ready' })
  const { loadMoreItems, search, setSpotlightOpen } = useStore.getState()
  const changeSearch = async () => {
    if (action === 'spotlight') {
      setSpotlightOpen(true)
      setSpotlightOpen(false)
    } else {
      await search(action === 'clear' ? '' : 'query')
    }
  }
  await loadMoreItems()
  expect(useStore.getState().loadMoreFailed).toBe(true)
  await changeSearch()
  expect(useStore.getState().loadMoreFailed).toBe(false)
  const pending = loadMoreItems()
  await changeSearch()
  late.reject(new Error('obsolete'))
  await pending
  expect(useStore.getState()).toMatchObject({ items: [A], nextCursor: 1, isLoadingMore: false, loadMoreFailed: false })
  expect(api.getItems).toHaveBeenCalledTimes(2)
})

test('search commits only the current query, including clearing the query', async () => {
  const older = deferred<SearchResult>()
  const newer = deferred<SearchResult>()
  api.searchItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  const { useStore } = await import('./store')
  const first = useStore.getState().search('alpha')
  const second = useStore.getState().search('beta')
  newer.resolve({ items: [B], total: 1 })
  await second
  older.resolve({ items: [A], total: 1 })
  await first
  expect(useStore.getState().searchResults).toEqual([B])
  const late = deferred<SearchResult>()
  api.searchItems.mockReturnValueOnce(late.promise)
  const pending = useStore.getState().search('alpha')
  await useStore.getState().search('')
  late.resolve({ items: [A], total: 1 })
  await pending
  expect(useStore.getState().searchResults).toEqual([])
})

test('deleting A preserves a newer selection B but clears A when still selected', async () => {
  const deletion = deferred<boolean>()
  api.deleteItem.mockReturnValueOnce(deletion.promise).mockResolvedValue(true)
  api.getItems.mockResolvedValue(page([B]))
  const { useStore } = await import('./store')
  useStore.getState().selectItem(A)
  const pending = useStore.getState().deleteItem(A.id)
  useStore.getState().selectItem(B)
  deletion.resolve(true)
  await pending
  expect(useStore.getState().selectedItem).toEqual(B)
  useStore.getState().selectItem(A)
  await useStore.getState().deleteItem(A.id)
  expect(useStore.getState().selectedItem).toBeNull()
})

test('confirmed deletion stays removed when the follow-up refresh fails', async () => {
  api.deleteItem.mockResolvedValue(true)
  api.getItems.mockRejectedValue(new Error('offline'))
  const { useStore } = await import('./store')
  useStore.setState({ items: [A, B], searchResults: [A, B], selectedItem: A, totalItems: 5, nextCursor: 2 })
  const outcome = await useStore.getState().deleteItem(A.id)
  expect(outcome).toEqual({ status: 'deleted', refreshed: false })
  expect(useStore.getState().items).toEqual([B])
  expect(useStore.getState().searchResults).toEqual([B])
  expect(useStore.getState().selectedItem).toBeNull()
  expect(useStore.getState().totalItems).toBe(4)
  expect(useStore.getState().nextCursor).toBe(1)
  expect(useStore.getState().deleteFeedback?.kind).toBe('warning')
  expect(useStore.getState().deleteFeedback?.message).toContain('已删除')
  expect(useStore.getState().deletingItemId).toBeNull()
})

async function overlappingDelete(deleted: boolean) {
  const started = deferred<void>()
  const stale = deferred<ItemListResult>()
  const current = deferred<ItemListResult>()
  api.deleteItem.mockResolvedValueOnce(deleted)
  api.getItems.mockImplementationOnce(() => {
    started.resolve()
    return stale.promise
  }).mockReturnValueOnce(current.promise)
  const { useStore } = await import('./store')
  useStore.setState({ items: [A, B], totalItems: 2, listStatus: 'ready' })
  const deletion = useStore.getState().deleteItem(A.id)
  await started.promise
  const refresh = useStore.getState().loadItems()
  return { useStore, deletion, refresh, stale, current }
}

test.each([true, false])('a late refresh failure cannot overwrite a newer page (deleted: %s)', async (deleted) => {
  const { useStore, deletion, refresh, stale, current } = await overlappingDelete(deleted)
  current.resolve(page([B]))
  expect(await refresh).toBe(true)
  stale.reject(new Error('obsolete'))
  expect(await deletion).toEqual({ status: deleted ? 'deleted' : 'not_found', refreshed: true })
  expect(useStore.getState().deleteFeedback?.kind).toBe('success')
  expect(useStore.getState().deleteFeedback?.message).toContain(deleted ? '已删除' : '已不存在')
  expect(api.deleteItem).toHaveBeenCalledOnce()
  expect(api.getItems).toHaveBeenCalledTimes(2)
})

test.each([true, false])('only a current failure can warn for a visible receipt (dismissed: %s)', async (dismissed) => {
  const { useStore, deletion, refresh, stale, current } = await overlappingDelete(true)
  if (dismissed) useStore.getState().clearDeleteFeedback()
  stale.resolve(page([A]))
  expect(await deletion).toEqual({ status: 'deleted', refreshed: false })
  expect(useStore.getState().isLoading).toBe(true)
  expect(useStore.getState().deleteFeedback?.kind).toBe(dismissed ? undefined : 'success')
  current.reject(new Error('offline'))
  expect(await refresh).toBe(false)
  expect(useStore.getState().items).toEqual([B])
  expect(useStore.getState().deleteFeedback?.kind).toBe(dismissed ? undefined : 'warning')
  api.getItems.mockResolvedValueOnce(page([B]))
  expect(await useStore.getState().loadItems()).toBe(true)
  expect(useStore.getState().deleteFeedback?.kind).toBe(dismissed ? undefined : 'success')
  expect(api.deleteItem).toHaveBeenCalledOnce()
  expect(api.getItems).toHaveBeenCalledTimes(3)
})

test('a replacement page cannot revive feedback from a previous deletion', async () => {
  const { useStore, deletion, refresh, stale, current } = await overlappingDelete(true)
  stale.reject(new Error('obsolete'))
  await deletion
  expect(useStore.getState().deleteFeedback?.kind).toBe('success')
  api.deleteItem.mockResolvedValueOnce(false)
  api.getItems.mockResolvedValueOnce(page([]))
  await useStore.getState().deleteItem(B.id)
  current.reject(new Error('earlier refresh'))
  expect(await refresh).toBe(false)
  expect(useStore.getState().deleteFeedback?.kind).toBe('success')
  expect(useStore.getState().deleteFeedback?.message).toContain('已不存在')
  expect(api.deleteItem).toHaveBeenCalledTimes(2)
  expect(api.getItems).toHaveBeenCalledTimes(3)
})

test('a false deletion receipt is explicit not-found and reconciles stale rows', async () => {
  api.deleteItem.mockResolvedValue(false)
  api.getItems.mockResolvedValue(page([B]))
  const { useStore } = await import('./store')
  useStore.setState({ items: [A, B], selectedItem: A })
  await expect(useStore.getState().deleteItem(A.id)).resolves.toEqual({ status: 'not_found', refreshed: true })
  expect(useStore.getState().items).toEqual([B])
  expect(useStore.getState().deleteFeedback?.message).toContain('已不存在')
})

test('failed deletion remains visible and preserves data and selection', async () => {
  api.deleteItem.mockRejectedValue(new Error('database unavailable'))
  const { useStore } = await import('./store')
  useStore.setState({ items: [A, B], selectedItem: A })
  await expect(useStore.getState().deleteItem(A.id)).resolves.toEqual({ status: 'failed', message: 'database unavailable' })
  expect(useStore.getState().items).toEqual([A, B])
  expect(useStore.getState().selectedItem).toEqual(A)
  expect(useStore.getState().deleteFeedback?.kind).toBe('error')
  expect(useStore.getState().deletingItemId).toBeNull()
  expect(api.getItems).not.toHaveBeenCalled()
})

test('pending deletion is exposed and duplicate submissions do not issue another mutation', async () => {
  const deletion = deferred<boolean>()
  api.deleteItem.mockReturnValue(deletion.promise)
  api.getItems.mockResolvedValue(page([]))
  const { useStore } = await import('./store')
  const pending = useStore.getState().deleteItem(A.id)
  expect(useStore.getState().deletingItemId).toBe(A.id)
  await expect(useStore.getState().deleteItem(A.id)).resolves.toEqual({ status: 'pending' })
  expect(api.deleteItem).toHaveBeenCalledTimes(1)
  deletion.resolve(true)
  await pending
  expect(useStore.getState().deletingItemId).toBeNull()
})

test('a pre-deletion search cannot restore a removed result', async () => {
  const search = deferred<SearchResult>()
  api.searchItems.mockReturnValueOnce(search.promise)
  api.deleteItem.mockResolvedValue(true)
  api.getItems.mockResolvedValue(page([B]))
  const { useStore } = await import('./store')
  useStore.setState({ items: [A, B], searchResults: [A, B] })
  const pending = useStore.getState().search('query')
  await useStore.getState().deleteItem(A.id)
  search.resolve({ items: [A, B], total: 2 })
  await pending
  expect(useStore.getState().searchResults).toEqual([B])
})

test('an off-page selection follows its first accepted row, not a duplicate on another page', async () => {
  const fresh = { ...B, content: 'Revised body' }
  api.getItems.mockResolvedValueOnce(page([A], 1))
    .mockResolvedValueOnce(page([fresh], 2))
    .mockResolvedValueOnce(page([B]))
  const { useStore } = await import('./store')
  const { selectItem, setView, loadItems, loadMoreItems } = useStore.getState()
  selectItem(B)
  setView('commit')
  await loadItems()
  expect(useStore.getState().selectedItem).toBe(B)
  await loadMoreItems()
  expect(useStore.getState().selectedItem).toBe(fresh)
  await loadMoreItems()
  expect(useStore.getState()).toMatchObject({ selectedItem: fresh, items: [A, fresh], view: 'commit' })
})

test.each([false, true])('a new pick of the same ID wins over an older page (append: %s)', async (append) => {
  const older = deferred<ItemListResult>()
  api.getItems.mockReturnValueOnce(older.promise)
  const { useStore } = await import('./store')
  useStore.setState({ selectedItem: B, items: [A], nextCursor: 1, listStatus: 'ready' })
  const { loadItems, loadMoreItems, selectItem } = useStore.getState()
  const pending = append ? loadMoreItems() : loadItems()
  const newer = { ...B, content: 'Just selected' }
  selectItem(newer)
  older.resolve(page([{ ...B, content: 'Earlier result' }]))
  await pending
  expect(useStore.getState().selectedItem).toBe(newer)
})

test('a summary-only row cannot replace the selected body', async () => {
  const selected = { ...B, content: 'Full body' }
  api.getItems.mockResolvedValueOnce({ ...page([B]), items: [{ ...B, content: undefined }] })
  const { useStore } = await import('./store')
  useStore.getState().selectItem(selected)
  await useStore.getState().loadItems()
  expect(useStore.getState().selectedItem).toBe(selected)
})
