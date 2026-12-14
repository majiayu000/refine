import { create } from 'zustand'
import { getApiClient } from './api/client'
import type { ApiCapabilities, Item } from './api/types'

const PAGE_SIZE = 50
const api = getApiClient()
let loadItemsRequest = 0
let searchRequest = 0
// A new search dismisses pagination notices without discarding a valid page.
let pageNoticeVersion = 0

export type DeleteItemOutcome =
  | { status: 'deleted' | 'not_found'; refreshed: boolean }
  | { status: 'failed'; message: string }
  | { status: 'pending' }

interface DeleteFeedback {
  kind: 'success' | 'warning' | 'error'
  message: string
}

interface AppState {
  // 状态
  apiCapabilities: ApiCapabilities
  items: Item[]
  totalItems: number
  nextCursor: number | null
  selectedItem: Item | null
  view: 'items' | 'commit'
  searchQuery: string
  searchResults: Item[]
  listStatus: 'initial' | 'ready' | 'failed'
  isLoading: boolean
  isLoadingMore: boolean
  loadMoreFailed: boolean
  isSpotlightOpen: boolean
  deletingItemId: string | null
  deleteFeedback: DeleteFeedback | null
  // Keep the confirmation until a fresh first page commits, even if its banner was dismissed.
  pendingDeleteRefresh: { kind: 'success'; message: string } | null

  // 操作
  loadItems: () => Promise<boolean>
  loadMoreItems: () => Promise<void>
  selectItem: (item: Item | null) => void
  setView: (view: AppState['view']) => void
  search: (query: string) => Promise<void>
  createItem: (params: { title: string; summary: string; content: string }) => Promise<void>
  deleteItem: (id: string) => Promise<DeleteItemOutcome>
  clearDeleteFeedback: () => void
  setSpotlightOpen: (open: boolean) => void
}

// The detail pane holds an Item snapshot, not an ID. Follow an accepted row,
// but never overwrite a later pick or clear a selection outside this page.
function selectionAfterPage(current: Item | null, atStart: Item | null, rows: Item[]) {
  if (!current || current !== atStart) return current
  const match = rows.find(row => row.id === current.id)
  // Both list adapters return full ItemDto rows. Never substitute a summary-only row.
  return typeof match?.content === 'string' ? match : current
}

export const useStore = create<AppState>((set, get) => ({
  apiCapabilities: api.getCapabilities(),
  items: [],
  totalItems: 0,
  nextCursor: null,
  selectedItem: null,
  view: 'items',
  searchQuery: '',
  searchResults: [],
  listStatus: 'initial',
  isLoading: false,
  isLoadingMore: false,
  loadMoreFailed: false,
  isSpotlightOpen: false,
  deletingItemId: null,
  deleteFeedback: null,
  pendingDeleteRefresh: null,

  loadItems: async () => {
    const request = ++loadItemsRequest
    const selectionAtStart = get().selectedItem
    set({ isLoading: true, isLoadingMore: false, loadMoreFailed: false })
    try {
      const result = await api.getItems({ cursor: 0, limit: PAGE_SIZE })
      if (request !== loadItemsRequest) return false
      const { deleteFeedback, pendingDeleteRefresh, selectedItem } = get()
      set({
        items: result.items,
        selectedItem: selectionAfterPage(selectedItem, selectionAtStart, result.items),
        totalItems: result.total,
        nextCursor: result.nextCursor,
        listStatus: 'ready',
        deleteFeedback: deleteFeedback?.kind === 'warning' ? pendingDeleteRefresh : deleteFeedback,
        pendingDeleteRefresh: null,
        isLoading: false,
      })
      return true
    } catch {
      if (request !== loadItemsRequest) return false
      // Retain the last snapshot, not the adapter's error or a fabricated empty page.
      const { deleteFeedback, pendingDeleteRefresh } = get()
      set({
        listStatus: 'failed',
        isLoading: false,
        isLoadingMore: false,
        deleteFeedback: pendingDeleteRefresh && deleteFeedback === pendingDeleteRefresh
          ? { kind: 'warning', message: `${pendingDeleteRefresh.message}列表刷新未完成，可稍后刷新。` }
          : deleteFeedback,
      })
      return false
    }
  },

  loadMoreItems: async () => {
    const { isLoading, isLoadingMore, nextCursor, listStatus, selectedItem: selectionAtStart } = get()
    if (isLoading || isLoadingMore || nextCursor == null || listStatus === 'failed') {
      return
    }

    const request = loadItemsRequest
    const notice = pageNoticeVersion
    set({ isLoadingMore: true, loadMoreFailed: false })
    try {
      const result = await api.getItems({ cursor: nextCursor, limit: PAGE_SIZE })
      if (request !== loadItemsRequest) return
      set((state) => {
        const existingIds = new Set(state.items.map((item) => item.id))
        const appended = result.items.filter((item) => !existingIds.has(item.id))
        return {
          items: state.items.concat(appended),
          selectedItem: selectionAfterPage(state.selectedItem, selectionAtStart, appended),
          totalItems: result.total,
          nextCursor: result.nextCursor,
          isLoadingMore: false,
        }
      })
    } catch {
      if (request !== loadItemsRequest) return
      set({
        isLoadingMore: false,
        loadMoreFailed: notice === pageNoticeVersion && !get().isSpotlightOpen,
      })
    }
  },

  selectItem: (item) => {
    // An explicit pick, even of the same row, navigates. Clearing a selection does not.
    set(item ? { selectedItem: item, view: 'items' } : { selectedItem: null })
  },

  setView: (view) => set({ view }),

  search: async (query) => {
    const request = ++searchRequest
    pageNoticeVersion += 1
    set({ searchQuery: query, loadMoreFailed: false })
    if (!query.trim()) {
      set({ searchResults: [] })
      return
    }
    try {
      const result = await api.searchItems(query)
      if (request !== searchRequest) return
      set({ searchResults: result.items })
    } catch (error) {
      if (request !== searchRequest) return
      console.error('搜索失败:', error)
    }
  },

  createItem: async (params) => {
    try {
      await api.createItem(params)
      await get().loadItems()
    } catch (error) {
      console.error('创建失败:', error)
    }
  },

  deleteItem: async (id) => {
    if (get().deletingItemId !== null) return { status: 'pending' }
    set({ deletingItemId: id, deleteFeedback: null, pendingDeleteRefresh: null })
    try {
      const deleted = await api.deleteItem(id)
      if (typeof deleted !== 'boolean') throw new Error('服务未返回有效的删除结果，请刷新后确认。')
      const status = deleted ? 'deleted' : 'not_found'
      const message = deleted ? '知识已删除。' : '该知识已不存在，已移除过期显示。'
      const confirmation = { kind: 'success' as const, message }
      // No earlier page/search snapshot may resurrect a confirmed deletion.
      loadItemsRequest += 1
      searchRequest += 1
      set((state) => {
        const wasLoaded = state.items.some((item) => item.id === id)
        const wasKnown = wasLoaded || state.searchResults.some((item) => item.id === id) || state.selectedItem?.id === id
        return {
          items: state.items.filter((item) => item.id !== id),
          searchResults: state.searchResults.filter((item) => item.id !== id),
          selectedItem: state.selectedItem?.id === id ? null : state.selectedItem,
          totalItems: Math.max(0, state.totalItems - (wasKnown ? 1 : 0)),
          nextCursor: state.nextCursor === null ? null : Math.max(0, state.nextCursor - (wasLoaded ? 1 : 0)),
          isLoading: false,
          isLoadingMore: false,
          loadMoreFailed: false,
          deleteFeedback: confirmation,
          pendingDeleteRefresh: confirmation,
        }
      })
      // A superseded request also returns false. Only the winning page can report a failure.
      await get().loadItems()
      return { status, refreshed: get().pendingDeleteRefresh === null }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      set({ deleteFeedback: { kind: 'error', message: `删除未确认：${message}` } })
      return { status: 'failed', message }
    } finally {
      set({ deletingItemId: null })
    }
  },

  clearDeleteFeedback: () => set({ deleteFeedback: null }),

  setSpotlightOpen: (open) => {
    if (get().isSpotlightOpen === open) return
    pageNoticeVersion += 1
    set({ isSpotlightOpen: open, loadMoreFailed: false })
  },
}))
