import { describe, expect, test } from 'bun:test'

import { manualSyncError } from './manual-sync'

describe('manual outbox sync', () => {
  test('shows a negative acknowledgement without displaying raw background errors', async () => {
    const result = await manualSyncError(async () => ({ ok: false, message: 'internal error detail' }))
    expect(result).toBe('上次手动同步请求出错，请核对队列状态后重试。')
  })

  test('treats missing, rejected and malformed replies as unconfirmed, without retrying', async () => {
    const absent = '未收到手动同步确认，请先核对队列状态再决定是否重试。'
    for (const reply of [null, undefined, {}, false, { ok: 'true' }, { ok: 1 }]) {
      let calls = 0
      expect(await manualSyncError(async () => { calls++; return reply })).toBe(absent)
      expect(calls).toBe(1)
    }
    expect(await manualSyncError(async () => { throw new Error('unavailable') })).toBe(absent)
  })

  test('does not present an acknowledgement as proof of delivery', async () => {
    expect(await manualSyncError(async () => ({ ok: true, status: { failed: 1 } }))).toBe('')
  })
})
