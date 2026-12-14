/**
 * Spotlight - 全局搜索组件
 */

import { useState, useEffect, useRef, useCallback } from 'react'
import { motion, AnimatePresence } from 'framer-motion'
import {
  ArrowDown,
  ArrowUp,
  CornerDownLeft,
  LoaderCircle,
  Search,
} from 'lucide-react'
import { useStore } from '../lib/store'
import { spotlightRecent } from '../lib/spotlight-recent'
import { cn } from '../lib/utils'
import { getApiClient } from '../lib/api/client'
import type { Item } from '../lib/api/types'
import { getItemTypeMeta } from '../lib/item-type-meta'

interface SpotlightProps {
  isOpen: boolean
  onClose: () => void
}

export function Spotlight({ isOpen, onClose }: SpotlightProps) {
  const api = getApiClient()
  const [query, setQuery] = useState('')
  const [matches, setMatches] = useState<Item[]>([])
  const [selectedIndex, setSelectedIndex] = useState(0)
  const [searchStatus, setSearchStatus] = useState<'idle' | 'searching' | 'failed'>('idle')
  const [retryCount, setRetryCount] = useState(0)
  const failedSearch = useRef<{ api: typeof api; query: string; retryCount: number } | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const picked = useRef(false)
  const resultRefs = useRef<(HTMLButtonElement | null)[]>([])
  const { selectItem, items, isLoading, listStatus } = useStore()
  const recent = isOpen ? spotlightRecent(query, { items, isLoading, listStatus }) : null
  const results = recent?.rows ?? matches
  const isSearching = !recent && searchStatus === 'searching'

  const retrySearch = () => {
    inputRef.current?.focus()
    setRetryCount(count => count + 1)
  }

  useEffect(() => {
    // List snapshots still invalidate live hits (e.g. after a delete), but
    // they are not a retry of a failed search. Only remember this attempt.
    const failed = failedSearch.current
    if (isOpen && failed && failed.api === api && failed.query === query && failed.retryCount === retryCount) {
      return
    }
    failedSearch.current = null

    let active = true
    if (!isOpen) {
      setSearchStatus('idle')
      return
    }
    if (!query.trim()) {
      setMatches([])
      setSearchStatus('idle')
      return
    }

    // The previous rows must not be selectable while the new query is pending.
    setMatches([])
    setSearchStatus('searching')
    const timer = setTimeout(async () => {
      try {
        const result = await api.searchItems(query, 10)
        if (!active) return
        setMatches(result.items)
        setSearchStatus('idle')
      } catch {
        // An unavailable service is not a successful search with zero matches.
        if (!active) return
        failedSearch.current = { api, query, retryCount }
        setSearchStatus('failed')
      }
    }, 140)

    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [api, query, items, isOpen, retryCount])

  useEffect(() => {
    if (isOpen) {
      setQuery('')
      setSelectedIndex(0)
      const opener = document.activeElement
      const panel = panelRef.current
      picked.current = false
      const timer = setTimeout(() => {
        // Don't steal focus if the user already tabbed or clicked elsewhere.
        if (document.activeElement === opener) inputRef.current?.focus()
      }, 50)
      return () => {
        clearTimeout(timer)
        // Dismissal returns to the previous control. Picking a result navigates.
        if (picked.current || !(opener instanceof HTMLElement) || opener === document.body ||
            !opener.isConnected || opener.matches(':disabled') || opener.closest('[hidden]')) return
        const active = document.activeElement
        if (active === document.body || panel?.contains(active)) {
          opener.focus({ preventScroll: true })
        }
      }
    }
  }, [isOpen])

  useEffect(() => {
    setSelectedIndex((index) => {
      if (results.length === 0) {
        return 0
      }
      return Math.min(index, results.length - 1)
    })
  }, [results.length])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      // Leave candidate selection and confirmation to the IME, including its final 229 keydown.
      if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return
      switch (e.key) {
        case 'ArrowDown':
        case 'ArrowUp': {
          e.preventDefault()
          if (results.length > 0) {
            const step = e.key === 'ArrowDown' ? 1 : -1
            const next = Math.max(0, Math.min(selectedIndex + step, results.length - 1))
            setSelectedIndex(next)
            // Native scrolling is suppressed and focus stays on the search input.
            resultRefs.current[next]?.scrollIntoView({ block: 'nearest' })
          }
          break
        }
        case 'Enter':
          e.preventDefault()
          if (results[selectedIndex]) {
            picked.current = true
            selectItem(results[selectedIndex])
            onClose()
          }
          break
        case 'Escape':
          e.preventDefault()
          onClose()
          break
      }
    },
    [onClose, results, selectItem, selectedIndex]
  )

  return (
    <AnimatePresence>
      {isOpen && (
        <>
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={onClose}
            className="fixed inset-0 z-50 bg-slate-900/48 backdrop-blur-sm"
          />

          <motion.div
            initial={{ opacity: 0, scale: 0.97, y: -12 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: -12 }}
            transition={{ duration: 0.2 }}
            className="fixed left-1/2 top-[12%] z-50 w-full max-w-2xl -translate-x-1/2 px-4"
          >
            <div ref={panelRef} className="overflow-hidden rounded-3xl border border-sand-200/85 bg-white/95 shadow-2xl">
              <div className="flex items-center gap-3 border-b border-sand-200/80 px-4 py-3.5 md:px-5">
                <span className="flex h-9 w-9 items-center justify-center rounded-xl border border-brand-200 bg-brand-50 text-brand-700">
                  <Search className="h-4.5 w-4.5" />
                </span>

                <input
                  ref={inputRef}
                  type="text"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={handleKeyDown}
                  placeholder="搜索知识、技能、代码片段..."
                  className="flex-1 bg-transparent text-sm text-slate-800 placeholder:text-slate-400 focus:outline-none"
                />

                {isSearching ? (
                  <LoaderCircle className="h-4.5 w-4.5 animate-spin text-brand-700" />
                ) : (
                  <kbd className="rounded-md bg-sand-100 px-2 py-1 text-[11px] font-semibold text-sand-700">
                    ESC
                  </kbd>
                )}
              </div>

              <div className="max-h-80 overflow-y-auto py-2">
                {recent?.notice && (
                  <p role="status" className={cn('px-4 text-center text-sm text-slate-600', results.length ? 'py-2' : 'py-12')}>
                    {recent.notice}
                  </p>
                )}
                {results.length > 0 ? (
                  <>
                    <div className="px-4 py-1 text-[11px] font-semibold uppercase tracking-[0.15em] text-slate-500 md:px-5">
                      {recent ? '最近条目' : '搜索结果'}
                    </div>

                    {results.map((item, index) => {
                      const meta = getItemTypeMeta(item.item_type)
                      const Icon = meta.icon

                      // Scrolling under a stationary pointer can fire mouseenter. Only
                      // let pointer movement take selection back from the keyboard.
                      return (
                        <button
                          key={item.id}
                          ref={(node) => { resultRefs.current[index] = node }}
                          onClick={() => {
                            picked.current = true
                            selectItem(item)
                            onClose()
                          }}
                          onMouseMove={() => { if (index !== selectedIndex) setSelectedIndex(index) }}
                          className={cn(
                            'flex w-full items-start gap-3 px-4 py-2.5 text-left transition-colors md:px-5',
                            index === selectedIndex ? 'bg-brand-100/70' : 'hover:bg-slate-100/70'
                          )}
                        >
                          <span
                            className={cn(
                              'mt-0.5 inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-semibold',
                              meta.chipClass
                            )}
                          >
                            <Icon className="h-3.5 w-3.5" />
                            {meta.label}
                          </span>

                          <div className="min-w-0 flex-1">
                            <div className="truncate text-sm font-semibold text-slate-800">{item.title}</div>
                            <div className="mt-0.5 truncate text-xs text-slate-500">
                              {item.summary || '暂无摘要描述'}
                            </div>
                          </div>
                        </button>
                      )
                    })}
                  </>
                ) : recent ? null : isSearching ? (
                  <p role="status" className="py-12 text-center text-sm text-slate-500">正在搜索…</p>
                ) : searchStatus === 'failed' ? (
                  <div className="py-12 text-center text-slate-600">
                    <p role="alert" className="text-sm font-medium">搜索失败，暂时无法获取结果。</p>
                    <button
                      type="button"
                      onClick={retrySearch}
                      className="mt-3 rounded-lg border border-sand-200 px-3 py-1.5 text-sm hover:bg-sand-100"
                    >
                      重新搜索
                    </button>
                  </div>
                ) : (
                  <div className="py-12 text-center text-slate-500">
                    <p className="text-sm font-medium text-slate-700">没有找到匹配结果</p>
                    <p className="mt-1 text-xs text-slate-500">换个关键词再试试</p>
                  </div>
                )}
              </div>

              <div className="flex items-center gap-4 border-t border-sand-200/80 px-4 py-2.5 text-xs text-slate-500 md:px-5">
                <span className="inline-flex items-center gap-1">
                  <ArrowUp className="h-3.5 w-3.5" />
                  <ArrowDown className="h-3.5 w-3.5" />
                  导航
                </span>
                <span className="inline-flex items-center gap-1">
                  <CornerDownLeft className="h-3.5 w-3.5" />
                  选择
                </span>
              </div>
            </div>
          </motion.div>
        </>
      )}
    </AnimatePresence>
  )
}
