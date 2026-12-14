import { readFileSync } from 'node:fs'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Item, SearchResult } from '../lib/api/types'
import { spotlightRecent } from '../lib/spotlight-recent'

// Exercise the exact effect body without adding a DOM renderer dependency.
const source = readFileSync(new URL('./Spotlight.tsx', import.meta.url), 'utf8')
const match = source.match(/useEffect\(\(\) => \{([\s\S]*?)\n  \}, \[api, query, items, isOpen, retryCount\]\)/)
if (!match) throw new Error('Spotlight search effect was not found')
const effect = new Function('api', 'query', 'items', 'isOpen', 'retryCount', 'failedSearch', 'setMatches', 'setSearchStatus', 'setTimeout', 'clearTimeout', match[1])
const item = (id: string): Item => ({ id, item_type: 'knowledge', title: id, summary: '', content: '', tags: [], created_at: '2026-01-01T00:00:00Z' })
const A = item('a')
const B = item('b')
const RECENT = item('recent')
function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: Error) => void
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail })
  return { promise, resolve, reject }
}
function harness() {
  let cleanup: (() => void) | undefined
  const state = { results: [] as Item[], status: 'idle' as 'idle' | 'searching' | 'failed' }
  const searchItems = vi.fn()
  const api = { searchItems }
  const failedSearch = { current: null }
  return {
    state, searchItems,
    render(query: string, isOpen = true, { items = [RECENT], retryCount = 0, client = api } = {}) {
      cleanup?.()
      const recent = isOpen ? spotlightRecent(query, { items, isLoading: false, listStatus: 'ready' }) : null
      cleanup = effect(client, query, items, isOpen, retryCount, failedSearch,
        (matches: Item[]) => { state.results = recent?.rows ?? matches },
        (value: typeof state.status) => { state.status = value }, setTimeout, clearTimeout)
    },
  }
}
const flush = async () => { await Promise.resolve(); await Promise.resolve() }
beforeEach(() => { vi.useFakeTimers() })
afterEach(() => { vi.useRealTimers() })

test('whitespace shows the first six recent rows without a lookup, but real queries ignore list notices', () => {
  const h = harness()
  const items = Array.from({ length: 8 }, (_, index) => item(String(index)))
  for (const query of ['', ' ', '\t', '\u00a0', '\u3000', '\ufeff']) {
    h.render(query, true, { items })
    vi.advanceTimersByTime(1_000)
    expect(h.state).toEqual({ results: items.slice(0, 6), status: 'idle' })
  }
  expect(h.searchItems).not.toHaveBeenCalled()
  for (const listStatus of ['initial', 'ready', 'failed'] as const) {
    for (const isLoading of [true, false]) {
      expect(spotlightRecent(' 词 ', { items, listStatus, isLoading })).toBeNull()
    }
  }
})

test('a superseded success cannot replace current results', async () => {
  const h = harness()
  const older = deferred<SearchResult>()
  const newer = deferred<SearchResult>()
  h.searchItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  h.render('alpha'); vi.advanceTimersByTime(140)
  h.render('beta'); vi.advanceTimersByTime(140)
  newer.resolve({ items: [B], total: 1 }); await flush()
  older.resolve({ items: [A], total: 1 }); await flush()
  expect(h.state.results).toEqual([B])
  expect(h.state.status).toBe('idle')
})

test('a superseded error cannot clear the active loading state', async () => {
  const h = harness()
  const older = deferred<SearchResult>()
  const newer = deferred<SearchResult>()
  h.searchItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  h.render('alpha'); vi.advanceTimersByTime(140)
  h.render('beta'); vi.advanceTimersByTime(140)
  older.reject(new Error('obsolete request')); await flush()
  expect(h.state.status).toBe('searching')
  newer.resolve({ items: [B], total: 1 }); await flush()
  expect(h.state.results).toEqual([B])
  expect(h.state.status).toBe('idle')
})

test('clearing or dismissing invalidates in-flight searches', async () => {
  for (const dismiss of [false, true]) {
    const h = harness()
    const older = deferred<SearchResult>()
    h.searchItems.mockReturnValueOnce(older.promise)
    h.render('alpha'); vi.advanceTimersByTime(140)
    h.render('', !dismiss)
    older.resolve({ items: [A], total: 1 }); await flush()
    expect(h.state.status).toBe('idle')
    expect(h.state.results).toEqual(dismiss ? [] : [RECENT])
    h.render('')
    expect(h.state.results).toEqual([RECENT])
  }
})

test('recent and previous rows are not selectable during debounce or lookup', async () => {
  const h = harness()
  h.render('')
  expect(h.state.results).toEqual([RECENT])
  for (const [query, item] of [['alpha', A], ['beta', B]] as const) {
    const pending = deferred<SearchResult>()
    h.searchItems.mockReturnValueOnce(pending.promise)
    h.render(query)
    expect(h.state).toEqual({ results: [], status: 'searching' })
    vi.advanceTimersByTime(140)
    expect(h.state).toEqual({ results: [], status: 'searching' })
    pending.resolve({ items: [item], total: 1 }); await flush()
    expect(h.state).toEqual({ results: [item], status: 'idle' })
  }
})

test('failed lookup differs from empty results and waits for an explicit retry', async () => {
  const h = harness()
  h.searchItems.mockRejectedValueOnce(new Error('private details'))
    .mockResolvedValueOnce({ items: [], total: 0 })
  h.render('alpha')
  vi.advanceTimersByTime(140); await flush()
  expect(h.state).toEqual({ results: [], status: 'failed' })
  vi.advanceTimersByTime(10_000)
  expect(h.searchItems).toHaveBeenCalledTimes(1)

  const feedback = source.match(/searchStatus === 'failed' \? \(([\s\S]*?)\) : \(/)?.[1]
  expect(feedback).toContain('role="alert"')
  expect(feedback).toContain('onClick={retrySearch}')
  const button = source.match(/const retrySearch = \(\) => \{([\s\S]*?)\n  \}/)
  if (!button) throw new Error('Spotlight retry handler was not found')
  const retry = new Function('inputRef', 'setRetryCount', button[1])
  const focus = vi.fn()
  let count = 0
  retry({ current: { focus } }, (update: (n: number) => number) => { count = update(count) })
  expect(focus).toHaveBeenCalledOnce()
  expect(count).toBe(1)
  h.render('alpha', true, { retryCount: count })
  expect(h.state.status).toBe('searching')
  vi.advanceTimersByTime(140); await flush()
  expect(h.state).toEqual({ results: [], status: 'idle' })
  expect(h.searchItems).toHaveBeenLastCalledWith('alpha', 10)
})

test('background list snapshots do not retry a failed search or a failed manual retry', async () => {
  const h = harness()
  h.searchItems.mockRejectedValue(new Error('offline'))
  for (const retryCount of [0, 1]) {
    h.render('alpha', true, { retryCount })
    vi.advanceTimersByTime(139)
    expect(h.searchItems).toHaveBeenCalledTimes(retryCount)
    vi.advanceTimersByTime(1); await flush()
    for (const items of [[RECENT], [RECENT, A], [], [B]]) {
      h.render('alpha', true, { items, retryCount })
      expect(h.state).toEqual({ results: [], status: 'failed' })
      vi.advanceTimersByTime(1_000); await flush()
      expect(h.searchItems).toHaveBeenCalledTimes(retryCount + 1)
    }
  }
})

test('failure does not block a new query, client or opening, or a cleared and retyped query', async () => {
  for (const change of ['edit', 'client', 'close', 'clear']) {
    const h = harness()
    h.searchItems.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce({ items: [B], total: 1 })
    h.render('alpha'); vi.advanceTimersByTime(140); await flush()
    if (change === 'close') h.render('alpha', false)
    if (change === 'clear') {
      h.render('  ', true, { items: [B, A] })
      expect(h.state).toEqual({ results: [B, A], status: 'idle' })
    }
    const query = change === 'edit' ? 'beta' : 'alpha'
    h.render(query, true, change === 'client' ? { client: { searchItems: h.searchItems } } : {})
    vi.advanceTimersByTime(140); await flush()
    expect(h.searchItems).toHaveBeenLastCalledWith(query, 10)
    expect(h.state).toEqual({ results: [B], status: 'idle' })
  }
})

test('a superseded failure cannot block invalidating a hit when the list drops it', async () => {
  const h = harness()
  const stale = deferred<SearchResult>()
  h.searchItems.mockReturnValueOnce(stale.promise)
    .mockResolvedValueOnce({ items: [A], total: 1 })
    .mockResolvedValueOnce({ items: [], total: 0 })
  h.render('alpha'); vi.advanceTimersByTime(140)
  h.render('alpha', true, { items: [A] }); vi.advanceTimersByTime(140); await flush()
  stale.reject(new Error('obsolete')); await flush()
  expect(h.state).toEqual({ results: [A], status: 'idle' })
  h.render('alpha', true, { items: [] })
  expect(h.state).toEqual({ results: [], status: 'searching' })
  vi.advanceTimersByTime(140); await flush()
  expect(h.searchItems).toHaveBeenCalledTimes(3)
  expect(h.state).toEqual({ results: [], status: 'idle' })
})

test('a stale failure cannot hide a newer hit or survive clearing and closing', async () => {
  const h = harness()
  const stale = deferred<SearchResult>()
  h.searchItems.mockReturnValueOnce(stale.promise).mockResolvedValueOnce({ items: [B], total: 1 })
  h.render('alpha'); vi.advanceTimersByTime(140)
  h.render('beta'); vi.advanceTimersByTime(140); await flush()
  stale.reject(new Error('obsolete')); await flush()
  expect(h.state).toEqual({ results: [B], status: 'idle' })

  for (const dismiss of [false, true]) {
    h.searchItems.mockRejectedValueOnce(new Error('offline'))
    h.render('gamma'); vi.advanceTimersByTime(140); await flush()
    expect(h.state.status).toBe('failed')
    h.render('', !dismiss)
    expect(h.state.status).toBe('idle')
    h.render('')
    expect(h.state.results).toEqual([RECENT])
  }
})

function opening() {
  const block = source.match(/useEffect\(\(\) => \{(\s+if \(isOpen\) \{[\s\S]*?)\n  \}, \[isOpen\]\)/)
  if (!block) throw new Error('Spotlight open effect was not found')
  const run = new Function('isOpen', 'inputRef', 'setQuery', 'setSelectedIndex', 'panelRef', 'picked', 'document', 'HTMLElement', block[1])
  class Control {
    focus = vi.fn()
    isConnected = true
    disabled = false
    hidden = false
    matches = (selector: string) => selector === ':disabled' && this.disabled
    closest = (selector: string): Control | null => selector === '[hidden]' && this.hidden ? this : null
  }
  const opener = new Control()
  const input = new Control()
  const doc = { activeElement: opener, body: new Control() }
  const picked = { current: false }
  const panel = { contains: (node: Control) => node === input }
  const open = () => run(true, { current: input }, vi.fn(), vi.fn(), { current: panel }, picked, doc, Control)
  return { open, opener, input, doc, picked }
}

test('only the current opening can focus the input after the delay', () => {
  const { open, input: { focus } } = opening()

  const close = open()
  vi.advanceTimersByTime(20)
  close?.()
  const closeAgain = open()
  vi.advanceTimersByTime(49)
  expect(focus).not.toHaveBeenCalled()
  vi.advanceTimersByTime(1)
  expect(focus).toHaveBeenCalledTimes(1)
  closeAgain?.()

  const unmount = open()
  unmount?.()
  vi.advanceTimersByTime(50)
  expect(focus).toHaveBeenCalledTimes(1)
})

test('dismissal restores the opener from the input or a backdrop blur, but a pick does not', () => {
  for (const source of ['input', 'backdrop', 'pick']) {
    const { open, opener, input, doc, picked } = opening()
    const close = open()
    vi.advanceTimersByTime(50)
    doc.activeElement = source === 'backdrop' ? doc.body : input
    picked.current = source === 'pick'
    close()
    if (picked.current) expect(opener.focus).not.toHaveBeenCalled()
    else expect(opener.focus).toHaveBeenCalledWith({ preventScroll: true })
  }
})

test('Spotlight leaves an intentional focus change alone during and after its delay', () => {
  const { open, doc, input, opener } = opening()
  const cancel = open()
  doc.activeElement = { ...opener, focus: vi.fn() }
  vi.advanceTimersByTime(50)
  expect(input.focus).not.toHaveBeenCalled()
  cancel()
  expect(opener.focus).not.toHaveBeenCalled()
})

test('dismissal ignores an opener that disappeared or became unavailable', () => {
  for (const state of ['detached', 'disabled', 'hidden']) {
    const { open, doc, opener, input } = opening()
    const close = open()
    doc.activeElement = input
    opener.isConnected = state !== 'detached'
    opener.disabled = state === 'disabled'
    opener.hidden = state === 'hidden'
    close()
    expect(opener.focus).not.toHaveBeenCalled()
  }
})

// Exercise the actual input and window handlers: an Escape ignored by the
// input still bubbles to App. No native IME or DOM is required for this check.
const appSource = readFileSync(new URL('../App.tsx', import.meta.url), 'utf8')
const inputBody = source.match(/\(e: React\.KeyboardEvent\) => \{([\s\S]*?)\n    \},\n/)
const windowBody = appSource.match(/const handleKeyDown = \(e: KeyboardEvent\) => \{([\s\S]*?)\n    \}\n/)
if (!inputBody || !windowBody) throw new Error('Spotlight keyboard handlers were not found')
const inputKey = new Function('e', 'results', 'selectedIndex', 'setSelectedIndex', 'selectItem', 'onClose', 'resultRefs', 'picked', inputBody[1])
const windowKey = new Function('e', 'setSpotlightOpen', windowBody[1])

function press(key: string, options: Partial<KeyboardEvent> = {}, selected = 1, rows = [A, B, RECENT], picked = { current: false }) {
  const actions: string[] = []
  const preventDefault = () => actions.push('prevent')
  const nativeEvent = { key, preventDefault, ...options }
  const buttons = rows.map(row => ({
    scrollIntoView: (options: ScrollIntoViewOptions) => actions.push('reveal:' + row.id + ':' + options.block),
  }))
  inputKey({ key, nativeEvent, preventDefault }, rows, selected,
    (change: number | ((index: number) => number)) => {
      actions.push('index:' + (typeof change === 'function' ? change(selected) : change))
    },
    (row: Item) => actions.push('select:' + row.id), () => actions.push('close'), { current: buttons }, picked)
  windowKey(nativeEvent, (open: boolean) => actions.push('open:' + open))
  return actions
}

test('only Enter on a real result marks a pick instead of a dismissal', () => {
  const picked = { current: false }
  press('Enter', {}, 0, [], picked)
  press('Enter', { isComposing: true }, 0, [A], picked)
  press('Escape', {}, 0, [A], picked)
  expect(picked.current).toBe(false)
  press('Enter', {}, 0, [A], picked)
  expect(picked.current).toBe(true)
})

test('composition keys stay with the IME, including a final keydown marked only by 229', () => {
  for (const options of [{ isComposing: true }, { isComposing: false, keyCode: 229 }]) {
    for (const key of ['Enter', 'ArrowUp', 'ArrowDown', 'Escape']) {
      expect(press(key, options)).toEqual([])
    }
    expect(press('k', { ...options, metaKey: true })).toEqual([])
    expect(press('k', { ...options, ctrlKey: true })).toEqual([])
  }
})

test('normal selection, navigation, dismissal and global shortcuts still work', () => {
  expect(press('Enter', { isComposing: false, keyCode: 13 })).toEqual(['prevent', 'select:b', 'close'])
  expect(press('ArrowUp')).toEqual(['prevent', 'index:0', 'reveal:a:nearest'])
  expect(press('ArrowDown')).toEqual(['prevent', 'index:2', 'reveal:recent:nearest'])
  expect(press('Escape')).toContain('close')
  expect(press('Escape')).toContain('open:false')
  expect(press('k', { metaKey: true })).toEqual(['prevent', 'open:true'])
  expect(press('k', { ctrlKey: true })).toEqual(['prevent', 'open:true'])
  expect(press('k')).toEqual([])
})

test('the first normal Enter or Escape after composition is not swallowed', () => {
  for (const key of ['Enter', 'Escape']) {
    expect(press(key, { isComposing: true })).toEqual([])
    expect(press(key, { isComposing: false, keyCode: 229 })).toEqual([])
    expect(press(key, { isComposing: false, keyCode: key === 'Enter' ? 13 : 27 })).toContain('close')
  }
})

test('arrows reveal the exact row used by Enter, even at either boundary of a full list', () => {
  const rows = Array.from({ length: 10 }, (_, index) => item(String(index)))
  for (const selected of rows.keys()) {
    for (const step of [-1, 1]) {
      const next = Math.max(0, Math.min(selected + step, rows.length - 1))
      const key = step === 1 ? 'ArrowDown' : 'ArrowUp'
      expect(press(key, {}, selected, rows)).toEqual(['prevent', 'index:' + next, 'reveal:' + next + ':nearest'])
      expect(press('Enter', {}, next, rows)).toEqual(['prevent', 'select:' + next, 'close'])
    }
  }
  expect(press('ArrowDown', {}, 0, [])).toEqual(['prevent'])
  expect(press('ArrowUp', {}, 0, [])).toEqual(['prevent'])
})
