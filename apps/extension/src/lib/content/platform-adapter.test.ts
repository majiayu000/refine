import { expect, test } from 'bun:test'
import { resolveQuickSaveTargetFromLink } from './platform-adapter'

test('quick-save resolves sidebar hrefs using the same base as the anchor', () => {
  const page = 'https://claude.ai/chat/current'
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'window')
  Object.defineProperty(globalThis, 'window', { configurable: true, value: { location: new URL(page) } })
  try {
    const target = (href: string, baseURI = page) => resolveQuickSaveTargetFromLink(
      { baseURI, getAttribute: () => href } as unknown as HTMLAnchorElement,
      url => new URL(url).pathname.match(/^\/chat\/[^/]+$/)?.[0] ?? null,
    )
    expect(target('other')).toEqual({ url: 'https://claude.ai/chat/other', conversationKey: '/chat/other' })
    expect(target('?view=full')).toEqual({ url: page + '?view=full', conversationKey: '/chat/current' })
    expect(target('/chat/absolute')?.conversationKey).toBe('/chat/absolute')
    expect(target('chat/other', 'https://example.test/')).toBeNull()
  } finally {
    if (previous) Object.defineProperty(globalThis, 'window', previous)
    else Reflect.deleteProperty(globalThis, 'window')
  }
})
