import { expect, test } from 'bun:test'
import { readSiteEnabled, SITE_SETTINGS_STORAGE_KEY, writeSiteEnabled } from './recommendation-engine'

test('overlapping site choices survive and take precedence over legacy settings', async () => {
  const previous = globalThis.chrome
  const a = 'chatgpt:chatgpt.com'
  const b = 'claude:claude.ai'
  const c = 'gemini:gemini.google.com'
  const legacy = { [c]: false }
  const data: Record<string, unknown> = { [SITE_SETTINGS_STORAGE_KEY]: legacy }
  globalThis.chrome = {
    storage: { local: {
      get: async (keys: string[]) => Object.fromEntries(keys.map(key => [key, data[key]])),
      set: async (values: Record<string, unknown>) => { Object.assign(data, values) },
    } },
  } as unknown as typeof chrome
  try {
    const read = () => Promise.all([a, b, c].map(readSiteEnabled))
    expect(await read()).toEqual([true, true, false])
    await Promise.all([writeSiteEnabled(a, false), writeSiteEnabled(b, false)])
    expect(await read()).toEqual([false, false, false])
    await writeSiteEnabled(c, true)
    expect(await read()).toEqual([false, false, true])
    expect(data[SITE_SETTINGS_STORAGE_KEY]).toEqual({ [c]: false })
  } finally {
    if (previous === undefined) Reflect.deleteProperty(globalThis, 'chrome')
    else globalThis.chrome = previous
  }
})
