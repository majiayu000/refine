import { readFileSync } from 'node:fs'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Item, SearchResult } from '../lib/api/types'

// Exercise the exact effect body without adding a DOM renderer dependency.
const source = readFileSync(new URL('./Spotlight.tsx', import.meta.url), 'utf8')
const match = source.match(/useEffect\(\(\) => \{([\s\S]*?)\n  \}, \[api, query, items, isOpen\]\)/)
if (!match) throw new Error('Spotlight search effect was not found')
const effect = new Function('api', 'query', 'items', 'isOpen', 'setResults', 'setIsSearching', 'setTimeout', 'clearTimeout', match[1])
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
  const state = { results: [] as Item[], searching: false }
  const searchItems = vi.fn()
  return {
    state, searchItems,
    render(query: string, isOpen = true) {
      cleanup?.()
      cleanup = effect({ searchItems }, query, [RECENT], isOpen,
        (value: Item[]) => { state.results = value },
        (value: boolean) => { state.searching = value }, setTimeout, clearTimeout)
    },
  }
}
const flush = async () => { await Promise.resolve(); await Promise.resolve() }
beforeEach(() => { vi.useFakeTimers() })
afterEach(() => { vi.useRealTimers() })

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
  expect(h.state.searching).toBe(false)
})

test('a superseded error cannot clear the active loading state', async () => {
  const h = harness()
  const older = deferred<SearchResult>()
  const newer = deferred<SearchResult>()
  h.searchItems.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)
  h.render('alpha'); vi.advanceTimersByTime(140)
  h.render('beta'); vi.advanceTimersByTime(140)
  older.reject(new Error('obsolete request')); await flush()
  expect(h.state.searching).toBe(true)
  newer.resolve({ items: [B], total: 1 }); await flush()
  expect(h.state.results).toEqual([B])
  expect(h.state.searching).toBe(false)
})

test('clearing or dismissing invalidates in-flight searches', async () => {
  for (const dismiss of [false, true]) {
    const h = harness()
    const older = deferred<SearchResult>()
    h.searchItems.mockReturnValueOnce(older.promise)
    h.render('alpha'); vi.advanceTimersByTime(140)
    h.render('', !dismiss)
    older.resolve({ items: [A], total: 1 }); await flush()
    expect(h.state.searching).toBe(false)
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
    expect(h.state).toEqual({ results: [], searching: true })
    vi.advanceTimersByTime(140)
    expect(h.state).toEqual({ results: [], searching: true })
    pending.resolve({ items: [item], total: 1 }); await flush()
    expect(h.state).toEqual({ results: [item], searching: false })
  }
})

test('only the current opening can focus the input after the delay', () => {
  const block = source.match(/useEffect\(\(\) => \{(\s+if \(isOpen\) \{[\s\S]*?)\n  \}, \[isOpen\]\)/)
  if (!block) throw new Error('Spotlight open effect was not found')
  const run = new Function('isOpen', 'inputRef', 'setQuery', 'setSelectedIndex', block[1])
  const focus = vi.fn()
  const inputRef = { current: { focus } }
  const open = () => run(true, inputRef, vi.fn(), vi.fn())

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

// Exercise the actual input and window handlers: an Escape ignored by the
// input still bubbles to App. No native IME or DOM is required for this check.
const appSource = readFileSync(new URL('../App.tsx', import.meta.url), 'utf8')
const inputBody = source.match(/\(e: React\.KeyboardEvent\) => \{([\s\S]*?)\n    \},\n/)
const windowBody = appSource.match(/const handleKeyDown = \(e: KeyboardEvent\) => \{([\s\S]*?)\n    \}\n/)
if (!inputBody || !windowBody) throw new Error('Spotlight keyboard handlers were not found')
const inputKey = new Function('e', 'results', 'selectedIndex', 'setSelectedIndex', 'selectItem', 'onClose', inputBody[1])
const windowKey = new Function('e', 'setSpotlightOpen', windowBody[1])

function press(key: string, options: Partial<KeyboardEvent> = {}) {
  const actions: string[] = []
  const preventDefault = () => actions.push('prevent')
  const nativeEvent = { key, preventDefault, ...options }
  inputKey({ key, nativeEvent, preventDefault }, [A, B, RECENT], 1,
    (change: (index: number) => number) => actions.push('index:' + change(1)),
    (row: Item) => actions.push('select:' + row.id), () => actions.push('close'))
  windowKey(nativeEvent, (open: boolean) => actions.push('open:' + open))
  return actions
}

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
  expect(press('ArrowUp')).toEqual(['prevent', 'index:0'])
  expect(press('ArrowDown')).toEqual(['prevent', 'index:2'])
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
