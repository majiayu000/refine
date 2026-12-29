import { useEffect, useReducer, useState } from 'react'
import { KeyRound, Search, Sparkles } from 'lucide-react'
import { useStore } from './lib/store'
import { createAuthFeedback } from './lib/auth-feedback'
import { Spotlight } from './components/Spotlight'
import { ItemList } from './components/ItemList'
import { ItemDetail } from './components/ItemDetail'
import { CommitDiscussion } from './components/CommitDiscussion'
import { getAuthToken, getAuthTokenError, setAuthToken } from './lib/tauri'

export default function App() {
  const {
    apiCapabilities, loadItems, isSpotlightOpen, setSpotlightOpen,
    deleteFeedback, clearDeleteFeedback, view, setView,
  } = useStore()
  // Keep the discussion through navigation, but not across auth changes.
  const [discussionKey, resetDiscussion] = useReducer((key: number) => key + 1, 0)
  const [authTokenInput, setAuthTokenInput] = useState('')
  const [hasAuthToken, setHasAuthToken] = useState(() => Boolean(getAuthToken()))
  const [authMessage, setAuthMessage] = useState(() => getAuthTokenError() || '')

  const [beginAuthFeedback] = useState(() => createAuthFeedback(setAuthMessage))

  const applyAuthToken = async () => {
    const report = beginAuthFeedback()
    const token = authTokenInput.trim()
    if (!token) {
      report('请输入 Bearer token；如需移除请使用“清除”。')
      return
    }
    try {
      const changed = token !== getAuthToken()
      setAuthToken(token)
      if (changed) resetDiscussion()
      setHasAuthToken(true)
      setAuthTokenInput('')
      const loaded = await loadItems()
      report(loaded ? 'Token 已保存，数据已刷新。' : 'Token 已保存，但列表未能刷新。')
    } catch (error) {
      report(error instanceof Error ? error.message : 'Token 保存失败。')
    }
  }

  const clearAuthToken = async () => {
    const report = beginAuthFeedback()
    try {
      setAuthToken('')
      resetDiscussion()
      setHasAuthToken(false)
      setAuthTokenInput('')
      const loaded = await loadItems()
      report(loaded ? 'Token 已清除，数据已刷新。' : 'Token 已清除，但列表未能刷新。')
    } catch (error) {
      report(error instanceof Error ? error.message : 'Token 清除失败。')
    }
  }

  useEffect(() => {
    loadItems()

    const handleKeyDown = (e: KeyboardEvent) => {
      // Composition keys also bubble here after the Spotlight input ignores them.
      if (e.isComposing || e.keyCode === 229) return
      if ((e.metaKey || e.ctrlKey) && e.key === 'k') {
        e.preventDefault()
        setSpotlightOpen(true)
      }
      if (e.key === 'Escape') {
        setSpotlightOpen(false)
      }
    }

    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [loadItems, setSpotlightOpen])

  return (
    <div className="relative h-screen overflow-hidden text-slate-900">
      <div className="pointer-events-none absolute -left-20 -top-24 h-80 w-80 animate-pulse-soft rounded-full bg-brand-300/45 blur-3xl" />
      <div className="pointer-events-none absolute -right-24 top-0 h-96 w-96 animate-pulse-soft rounded-full bg-orange-300/35 blur-3xl [animation-delay:600ms]" />
      <div className="app-grain pointer-events-none absolute inset-0 opacity-50" />

      <div className="relative z-10 grid h-full w-full grid-rows-[minmax(17rem,0.95fr)_minmax(0,1.05fr)] gap-4 p-4 md:grid-cols-[22rem_minmax(0,1fr)] md:grid-rows-1 md:gap-6 md:p-6">
        <aside className="animate-rise-in flex min-h-0 flex-col rounded-[28px] border border-sand-200/70 bg-white/80 shadow-soft backdrop-blur-xl">
          <header className="border-b border-sand-200/80 px-5 py-5">
            <div className="flex items-start justify-between gap-3">
              <div>
                <p className="text-[11px] uppercase tracking-[0.24em] text-brand-700">Knowledge Console</p>
                <h1 className="mt-2 font-display text-3xl leading-none text-slate-900">Refine</h1>
              </div>
              <span className="inline-flex items-center gap-1 rounded-full border border-brand-200 bg-brand-50 px-2.5 py-1 text-[11px] font-semibold text-brand-700">
                <Sparkles className="h-3.5 w-3.5" />
                Live
              </span>
            </div>
            <p className="mt-3 text-sm leading-relaxed text-slate-600">
              让知识、技能与代码片段沉淀成可复用资产。
            </p>
            {apiCapabilities.auth.supportsBearerToken && (
              <div className="mt-4 rounded-2xl border border-sand-200 bg-sand-50/80 p-3">
                <div className="flex items-center gap-2 text-xs font-semibold text-slate-700">
                  <KeyRound className="h-3.5 w-3.5 text-brand-700" />
                  API Bearer token
                  <span className="ml-auto text-[10px] font-medium text-slate-500">
                    {hasAuthToken ? '已配置' : '未配置'}
                  </span>
                </div>
                <input
                  type="password"
                  autoComplete="off"
                  value={authTokenInput}
                  onChange={(event) => setAuthTokenInput(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') void applyAuthToken()
                  }}
                  placeholder="输入 installer 使用的 token"
                  aria-label="API Bearer token"
                  className="mt-2 w-full rounded-xl border border-sand-200 bg-white px-3 py-2 text-xs text-slate-800 shadow-sm placeholder:text-slate-400"
                />
                <div className="mt-2 flex gap-2">
                  <button
                    type="button"
                    onClick={() => void applyAuthToken()}
                    className="rounded-lg bg-brand-700 px-3 py-1.5 text-[11px] font-semibold text-white"
                  >
                    应用并刷新
                  </button>
                  <button
                    type="button"
                    onClick={() => void clearAuthToken()}
                    disabled={!hasAuthToken}
                    className="rounded-lg border border-sand-200 bg-white px-3 py-1.5 text-[11px] font-semibold text-slate-600 disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    清除
                  </button>
                </div>
                {authMessage && <p className="mt-2 text-[10px] leading-relaxed text-slate-600">{authMessage}</p>}
              </div>
            )}
          </header>

          {deleteFeedback && (
            <div
              role={deleteFeedback.kind === 'error' ? 'alert' : 'status'}
              className={`mx-4 mt-3 rounded-xl border p-3 text-xs ${deleteFeedback.kind === 'error'
                ? 'border-red-200 bg-red-50 text-red-800'
                : deleteFeedback.kind === 'warning'
                  ? 'border-orange-200 bg-orange-50 text-orange-900'
                  : 'border-brand-200 bg-brand-50 text-brand-800'}`}
            >
              <p>{deleteFeedback.message}</p>
              <div className="mt-2 flex gap-3">
                {deleteFeedback.kind === 'warning' && (
                  <button type="button" onClick={() => void loadItems()} className="underline">
                    刷新列表
                  </button>
                )}
                <button type="button" onClick={clearDeleteFeedback} className="underline">关闭提示</button>
              </div>
            </div>
          )}

          <button
            onClick={() => setSpotlightOpen(true)}
            className="mx-4 mt-4 flex items-center gap-3 rounded-2xl border border-sand-200/90 bg-white/90 px-3.5 py-3 text-left text-sm shadow-sm transition-all hover:-translate-y-0.5 hover:border-brand-300 hover:shadow-glow"
          >
            <span className="flex h-8 w-8 items-center justify-center rounded-xl bg-brand-100 text-brand-700">
              <Search className="h-4 w-4" />
            </span>
            <span className="font-medium text-slate-700">搜索知识库</span>
            <kbd className="ml-auto rounded-md bg-sand-100 px-2 py-1 text-[11px] font-semibold text-sand-700">
              ⌘K
            </kbd>
          </button>

          <button type="button" onClick={() => setView(view === 'commit' ? 'items' : 'commit')} className="mx-4 mt-3 rounded-xl border px-3 py-2 text-sm">
            {view === 'commit' ? '返回知识列表' : '从 commit / PR 找讨论'}
          </button>
          <ItemList />
        </aside>

        <main className="animate-rise-in min-h-0 rounded-[28px] border border-sand-200/70 bg-white/78 shadow-soft backdrop-blur-xl [animation-delay:90ms]">
          <CommitDiscussion key={discussionKey} hidden={view !== 'commit'} />
          {view === 'items' && <ItemDetail />}
        </main>
      </div>

      <Spotlight isOpen={isSpotlightOpen} onClose={() => setSpotlightOpen(false)} />
    </div>
  )
}
