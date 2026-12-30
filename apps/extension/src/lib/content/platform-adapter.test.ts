import { expect, test } from 'bun:test'
import { extractConversationBySelectors, resolveQuickSaveTargetFromLink } from './platform-adapter'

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

interface TurnNode {
  order: number
  innerText: string
  textContent: string
  parentElement: TurnNode | null
  compareDocumentPosition(other: TurnNode): number
}

function turn(order: number, text: string, parentElement: TurnNode | null = null): TurnNode {
  return {
    order, parentElement, innerText: text, textContent: text,
    compareDocumentPosition(other) {
      return order < other.order ? 4 : order > other.order ? 2 : 0
    },
  }
}

function extractTurns(human: TurnNode[], assistant: TurnNode[], fallback: TurnNode[] = []) {
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'Node')
  Object.defineProperty(globalThis, 'Node', {
    configurable: true,
    value: { DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4 },
  })
  try {
    const groups: Record<string, TurnNode[]> = { '.human': human, '.assistant': assistant, '.human-fallback': fallback }
    const root = { querySelectorAll: (selector: string) => groups[selector] } as unknown as ParentNode
    return extractConversationBySelectors([
      { role: 'Human', selector: '.human-fallback' },
      { role: 'Assistant', selector: '.assistant' },
      { role: 'Human', selector: '.human' },
    ], root)
  } finally {
    if (previous) Object.defineProperty(globalThis, 'Node', previous)
    else Reflect.deleteProperty(globalThis, 'Node')
  }
}

test('nested fallback selectors do not turn one message into several', () => {
  const human = turn(0, '  same question  ')
  const nested = turn(1, 'same question', human)
  const deeper = turn(2, '\nsame question\n', nested)
  const assistant = turn(3, 'same answer')
  const innerAnswer = turn(4, 'same answer', assistant)
  expect(extractTurns([human], [innerAnswer, assistant], [nested, deeper, human])).toBe(
    'Human: same question\n\nAssistant: same answer',
  )
})

test('identical separate messages and differing nested turns stay distinct', () => {
  const first = turn(0, 'repeat')
  const sibling = turn(1, 'repeat')
  const outer = turn(2, 'answer')
  const otherText = turn(3, 'different text', outer)
  const otherRole = turn(4, 'answer', outer)
  expect(extractTurns([first, sibling, otherRole], [outer, otherText])).toBe(
    'Human: repeat\n\nHuman: repeat\n\nAssistant: answer\n\nAssistant: different text\n\nHuman: answer',
  )
})
