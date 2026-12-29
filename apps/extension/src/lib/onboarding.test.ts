import { expect, test } from 'bun:test'
import { hasOnboardingChange, markOnboardingTask, readOnboardingTaskState } from './onboarding'

test('concurrent completions preserve each other and existing onboarding progress', async () => {
  const previous = globalThis.chrome
  const legacy = { extracted: false, searched: false, reused: true, updatedAt: 7 }
  const data: Record<string, unknown> = { onboardingTasks: legacy }
  const writes: string[] = []
  globalThis.chrome = {
    storage: { local: {
      get: async (keys: string[]) => Object.fromEntries(keys.map(key => [key, data[key]])),
      set: async (values: Record<string, unknown>) => {
        writes.push(...Object.keys(values))
        Object.assign(data, values)
      },
    } },
  } as unknown as typeof chrome

  try {
    await Promise.all([markOnboardingTask('searched'), markOnboardingTask('extracted')])
    const state = await readOnboardingTaskState()
    expect([state.searched, state.extracted, state.reused]).toEqual([true, true, true])
    expect(state.updatedAt).toBeGreaterThan(legacy.updatedAt)
    expect(data.onboardingTasks).toBe(legacy)
    expect(writes).toHaveLength(2)
    expect(writes.every(key => hasOnboardingChange({ [key]: {} }))).toBe(true)
    expect(hasOnboardingChange({ onboardingTasks: {} })).toBe(true)
    expect(hasOnboardingChange({ stats: {} })).toBe(false)
    await markOnboardingTask('reused')
    await markOnboardingTask('searched')
    expect(writes).toHaveLength(2)
  } finally {
    if (previous === undefined) Reflect.deleteProperty(globalThis, 'chrome')
    else globalThis.chrome = previous
  }
})
