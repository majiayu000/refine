import { describe, expect, it } from 'vitest'
import { createAuthFeedback } from './auth-feedback'

describe('desktop token refresh feedback', () => {
  it.each([
    ['saved', 'cleared'],
    ['cleared', 'saved'],
  ])('ignores a late %s result after %s wins', async (first, second) => {
    const messages: string[] = []
    const begin = createAuthFeedback(message => messages.push(message))
    const stale = begin()
    let release!: () => void
    const oldRefresh = new Promise<void>(resolve => { release = resolve })
      .then(() => stale(first))
    const current = begin()
    current(second)
    release()
    await oldRefresh
    expect(messages).toEqual([second])
  })

  it('allows the current action to report validation or refresh failure', () => {
    const messages: string[] = []
    const begin = createAuthFeedback(message => messages.push(message))
    const old = begin()
    begin()('input required')
    old('saved')
    expect(messages).toEqual(['input required'])
  })
})
