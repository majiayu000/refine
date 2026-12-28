import { invoke } from '@tauri-apps/api/core'
import { expect, test, vi } from 'vitest'
import { createTauriAdapter } from './tauri'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

test.each(['knowledge', 'skill', 'snippet', 'observation'])('passes the %s filter to native get_items', async itemType => {
  vi.mocked(invoke).mockResolvedValueOnce({ items: [], total: 0, next_cursor: null })
  await createTauriAdapter().getItems({ item_type: itemType, cursor: 8, limit: 2 })
  expect(invoke).toHaveBeenLastCalledWith('get_items', { itemType, cursor: 8, limit: 2 })
})

test.each(['skill', 'snippet'] as const)('preserves %s when creating a native item', async itemType => {
  const fields = { title: 'T', summary: 'S', content: 'C', tags: ['tag'] }
  await createTauriAdapter().createItem({ ...fields, item_type: itemType })
  expect(invoke).toHaveBeenLastCalledWith('create_item', { ...fields, itemType })
})
