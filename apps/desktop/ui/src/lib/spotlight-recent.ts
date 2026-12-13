import type { useStore } from './store'

type ListSnapshot = Pick<ReturnType<typeof useStore.getState>, 'items' | 'isLoading' | 'listStatus'>

// A blank input shows the current list snapshot, not a search with zero hits.
export function spotlightRecent(query: string, { items, isLoading, listStatus }: ListSnapshot) {
  if (query.trim()) return null

  const rows = items.slice(0, 6)
  let notice: string | null = null
  if (isLoading) {
    notice = rows.length ? '正在刷新最近条目…' : '正在加载最近条目…'
  } else if (listStatus === 'failed') {
    notice = rows.length ? '刷新失败，最近条目可能不是最新的。' : '最近条目加载失败。可输入关键词尝试搜索。'
  } else if (!rows.length) {
    notice = listStatus === 'initial' ? '最近条目尚未加载。' : '暂无最近条目。'
  }
  return { rows, notice }
}
