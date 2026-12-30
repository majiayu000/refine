import { expect, test } from 'bun:test'
import { initQuickSaveEngine, type QuickSaveEngineOptions } from './quick-save-engine'

// Exercise the click and resume handlers without a real tab, account or service.
function sidebar(
  navigate: QuickSaveEngineOptions['navigateToTarget'],
  history?: { read(): Promise<Record<string, number>>; write(rows: Record<string, number>): void },
) {
  const location = { href: 'https://example.test/start' }
  const pending = new Map<string, string>()
  const saved: string[] = []
  const toasts: string[] = []
  const resets: Array<() => void> = []
  let changed!: () => void
  let accept = true

  class Button {
    dataset: Record<string, string> = {}
    style = {}
    disabled = false
    click!: () => void
    setAttribute() {}
    addEventListener(name: string, handler: (event: unknown) => void) {
      if (name === 'click') this.click = () => handler({ preventDefault() {}, stopPropagation() {} })
    }
  }
  const buttons = new Map<string, Button>()
  const links = ['a', 'b'].map((id) => ({
    href: 'https://example.test/' + id, dataset: {}, classList: { add() {} },
    appendChild(button: Button) { buttons.set(id, button) },
  }))
  const globals = {
    window: {
      location, addEventListener() {},
      requestAnimationFrame: queueMicrotask,
      setTimeout(callback: () => void, ms: number) { if (ms === 1_800) resets.push(callback) },
      sessionStorage: {
        getItem: (key: string) => pending.get(key),
        setItem: (key: string, value: string) => pending.set(key, value),
        removeItem: (key: string) => pending.delete(key),
      },
    },
    MutationObserver: class {
      constructor(callback: () => void) { changed = callback }
      observe() {}
    },
    document: {
      body: { appendChild(node: { textContent: string }) { toasts.push(node.textContent) } },
      createElement: () => new Button(), contains: () => true,
      querySelectorAll: (selector: string) => selector === 'a' ? links : [...buttons.values()],
    },
    chrome: {
      storage: { local: {
        get: (keys: string[]) => history && keys.includes('imported')
          ? history.read().then(imported => ({ imported })) : Promise.resolve({}),
        set: async (value: { imported?: Record<string, number> }) => {
          if (value.imported) history?.write(value.imported)
        },
      } },
      runtime: {
        onMessage: { addListener() {} },
        sendMessage(message: { payload: { url: string } }, reply: (value: unknown) => void) {
          if (accept) saved.push(message.payload.url)
          reply({ queued: accept, message: 'queue unavailable' })
        },
      },
    },
  }
  const previous = Object.keys(globals).map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)] as const)
  const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0))
  return {
    saved, pending, toasts, resets,
    button: (id: string) => buttons.get(id)!,
    allowSaves(value: boolean) { accept = value },
    async visit(id: string) { location.href = 'https://example.test/' + id; changed(); await tick() },
    async run(check: () => Promise<void>) {
      try {
        for (const [key, value] of Object.entries(globals)) {
          Object.defineProperty(globalThis, key, { configurable: true, value })
        }
        initQuickSaveEngine({
          source: 'claude', providerId: 'fixture', linkSelector: 'a',
          pendingStorageKey: 'pending', importedStorageKey: 'imported',
          resolveTarget: (link) => ({ url: link.href, conversationKey: link.href }),
          getConversationTitleFromLink: (link) => link.href,
          isSameConversation: (target) => location.href === target.url,
          isCurrentConversation: (key) => location.href === key,
          navigateToTarget: navigate, extractConversation: () => 'content ' + location.href,
          buttonCopy: { idleText: 'save', savingText: 'saving', doneText: 'done', errorText: 'error' },
        })
        await tick()
        await check()
      } finally {
        for (const [key, descriptor] of previous) {
          if (descriptor) Object.defineProperty(globalThis, key, descriptor)
          else Reflect.deleteProperty(globalThis, key)
        }
      }
    },
    tick,
  }
}

test('a history read failure cannot erase previous import marks or block a capture', async () => {
  for (const failures of [0, 1, Infinity]) {
    const previous = 'https://example.test/previous'
    const fresh = 'https://example.test/a'
    let history: Record<string, number> = { [previous]: 123 }
    let reads = 0, writes = 0
    const ui = sidebar(async () => true, {
      async read() {
        if (++reads <= failures) throw new Error('history unavailable')
        return { ...history }
      },
      write(rows) { history = rows; writes++ },
    })
    await ui.run(async () => {
      await ui.visit('a')
      ui.button('a').click()
      await ui.tick()
      expect(ui.saved).toEqual([fresh])
      expect(history[previous]).toBe(123)
      expect(writes).toBe(failures === Infinity ? 0 : 1)
      expect(Object.keys(history).sort()).toEqual(failures === Infinity ? [previous] : [fresh, previous])
    })
  }
})

test('a failed jump does not auto-save on the manual retry visit', async () => {
  for (const navigate of [async () => false, async () => { throw new Error('navigation failed') }]) {
    const ui = sidebar(navigate)
    await ui.run(async () => {
      const button = ui.button('a')
      button.click()
      await ui.tick()
      expect(button.dataset.state).toBe('error')
      await ui.visit('a')
      expect(ui.saved).toEqual([])
      button.click()
      await ui.tick()
      expect(ui.saved).toEqual(['https://example.test/a'])
    })
  }
})

test('a resumed queue failure leaves the original button available to retry', async () => {
  const ui = sidebar(async () => true)
  await ui.run(async () => {
    const button = ui.button('a')
    ui.allowSaves(false)
    button.click()
    await ui.tick()
    expect(button.disabled).toBe(true)
    await ui.visit('a')
    expect(ui.toasts[ui.toasts.length - 1]).toBe('queue unavailable')
    expect(ui.saved).toEqual([])
    expect(button.disabled).toBe(false)
    ui.allowSaves(true)
    button.click()
    await ui.tick()
    expect(ui.saved).toEqual(['https://example.test/a'])
    expect(button.dataset.state).toBe('imported')
  })
})

test('a late navigation failure and a stale reset cannot release a newer request', async () => {
  let finish!: (opened: boolean) => void
  const first = new Promise<boolean>((resolve) => { finish = resolve })
  let attempt = 0
  const ui = sidebar(async () => {
    attempt += 1
    if (attempt === 1) return false
    if (attempt === 2) return first
    return true
  })
  await ui.run(async () => {
    const a = ui.button('a')
    a.click()
    await ui.tick()
    a.click()
    await ui.tick()
    ui.resets.forEach((reset) => reset())
    expect(a.disabled).toBe(true)
    ui.button('b').click()
    await ui.tick()
    const newer = ui.pending.get('pending')
    expect(a.disabled).toBe(false)
    finish(false)
    await ui.tick()
    expect(ui.pending.get('pending')).toBe(newer)
    expect(ui.button('b').disabled).toBe(true)
    await ui.visit('b')
    expect(ui.saved).toEqual(['https://example.test/b'])
    expect(ui.button('b').dataset.state).toBe('imported')
    expect(ui.pending.size).toBe(0)
  })
})

test('a synchronous history failure after queueing must not report a failed capture', async () => {
  let reads = 0, writes = 0
  const ui = sidebar(async () => true, {
    read() {
      // The initial and click-time reads fail asynchronously. Chrome may
      // instead throw synchronously if its context is invalidated afterward.
      if (++reads <= 2) return Promise.reject(new Error('history unavailable'))
      throw new Error('history unavailable')
    },
    write() { writes++ },
  })
  await ui.run(async () => {
    await ui.visit('a')
    const button = ui.button('a')
    button.click()
    await ui.tick()
    expect(reads).toBe(3)
    expect(writes).toBe(0)
    expect(ui.saved).toEqual(['https://example.test/a'])
    expect(button.dataset.state).toBe('imported')
    expect(button.disabled).toBe(false)
    expect(ui.toasts[ui.toasts.length - 1]).toBe('会话已保存在本地队列，服务接收后再提炼')
  })
})
