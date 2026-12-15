import { expect, test } from 'bun:test'
import { markOnboardingTask, onboardingChanged, readOnboardingTaskState } from './onboarding'

test('concurrent tasks and a failed read preserve past onboarding progress', async () => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'chrome')
  const legacy = { extracted: true, updatedAt: 5 }
  const data: Record<string, unknown> = { onboardingTasks: legacy }
  const writes: Record<string, unknown>[] = []
  let rejectRead = false
  const local = {
    get: async (keys: string[]) => {
      if (rejectRead) throw new Error('simulated storage read failure')
      return Object.fromEntries(keys.map((key) => [key, data[key]]))
    },
    set: async (patch: Record<string, unknown>) => {
      writes.push(patch)
      Object.assign(data, patch)
    },
  }
  Object.defineProperty(globalThis, 'chrome', { configurable: true, value: { storage: { local } } })
  try {
    await Promise.all([markOnboardingTask('searched'), markOnboardingTask('reused')])
    const state = await readOnboardingTaskState()
    expect([state.extracted, state.searched, state.reused]).toEqual([true, true, true])
    expect(writes.every((patch) => Object.keys(patch).length === 1 && Object.values(patch)[0] === true)).toBe(true)
    expect(data['onboardingTasks.searched']).toBe(true)
    expect(data['onboardingTasks.reused']).toBe(true)
    await markOnboardingTask('reused')
    expect(writes.length).toBe(2)
    expect(writes.every(onboardingChanged)).toBe(true)
    expect(onboardingChanged({ onboardingTasks: {} })).toBe(true)
    expect(onboardingChanged({ stats: {} })).toBe(false)
    rejectRead = true
    await markOnboardingTask('searched')
    rejectRead = false
    const after = await readOnboardingTaskState()
    expect([after.extracted, after.searched, after.reused]).toEqual([true, true, true])
    expect(data.onboardingTasks).toBe(legacy)
    expect(writes.length).toBe(3)
    expect(writes[2]).toEqual({ 'onboardingTasks.searched': true })
  } finally {
    if (previous) Object.defineProperty(globalThis, 'chrome', previous)
    else Reflect.deleteProperty(globalThis, 'chrome')
  }
})
