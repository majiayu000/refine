import { describe, expect, test } from 'bun:test'

import { createPopupRefresh } from './popup-refresh'

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (error: Error) => void
  const promise = new Promise<T>((done, fail) => {
    resolve = done
    reject = fail
  })
  return { promise, resolve, reject }
}

function fixture() {
  const first = deferred<number | null>()
  const second = deferred<number | null>()
  const slow = deferred<number>()
  const started = deferred<boolean>()
  const state = { pending: -1, stats: -1, onboarding: -1 }
  let reads = 0
  let pause = ''
  const local = (name: string) => {
    if (pause !== name) return Promise.resolve(state.pending)
    pause = ''
    started.resolve(true)
    return slow.promise
  }
  const refresh = createPopupRefresh({
    readStatus: () => (++reads === 1 ? first : second).promise,
    applyStatus: (value) => { state.pending = value ?? -1 },
    readStats: () => local('stats'),
    applyStats: (value) => { state.stats = value },
    readOnboarding: () => local('onboarding'),
    applyOnboarding: (value) => { state.onboarding = value },
    resetLocal: () => { state.stats = state.onboarding = -1 },
  })
  return {
    first, second, state, refresh, slow, started,
    pauseAt: (name: string) => { pause = name },
    reads: () => reads,
  }
}

describe('popup status refresh', () => {
  test('ignores a late pending count or unavailable reply after a newer empty queue', async () => {
    for (const older of [1, null]) {
      const f = fixture()
      const old = f.refresh()
      const current = f.refresh()
      f.second.resolve(0)
      await current
      f.first.resolve(older)
      await old
      expect(f.state).toEqual({ pending: 0, stats: 0, onboarding: 0 })
      expect(f.reads()).toBe(2)
    }
  })

  test('does not hide a usable intermediate result while the next poll is pending', async () => {
    const f = fixture()
    const old = f.refresh()
    const current = f.refresh()
    f.first.resolve(1)
    await old
    expect(f.state).toEqual({ pending: 1, stats: 1, onboarding: 1 })
    f.second.resolve(null)
    await current
    expect(f.state).toEqual({ pending: -1, stats: -1, onboarding: -1 })
  })

  test('keeps the existing local fallback when the newest read fails', async () => {
    const f = fixture()
    f.pauseAt('onboarding')
    const current = f.refresh()
    f.first.resolve(1)
    await f.started.promise
    f.slow.reject(new Error('fixture'))
    await current
    expect(f.state).toEqual({ pending: 1, stats: -1, onboarding: -1 })
  })

  test('superseded local reads cannot restore stale data or reset current counters', async () => {
    for (const point of ['stats', 'onboarding']) {
      for (const fails of [false, true]) {
        const f = fixture()
        f.pauseAt(point)
        const old = f.refresh()
        f.first.resolve(1)
        await f.started.promise
        const current = f.refresh()
        f.second.resolve(0)
        await current
        if (fails) f.slow.reject(new Error('fixture'))
        else f.slow.resolve(1)
        await old
        expect(f.state).toEqual({ pending: 0, stats: 0, onboarding: 0 })
      }
    }
  })
})
