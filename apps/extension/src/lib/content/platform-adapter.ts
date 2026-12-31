import type { QuickSaveTarget } from './quick-save-engine'
import { delay, normalizeText } from './runtime'
import { assertCurrentCapture, contentFingerprint, type CaptureValidation } from './capture-context'

export interface ConversationTurnSelector {
  role: 'Human' | 'Assistant'
  selector: string
}

export interface StandardQuickSaveResolvers {
  resolveConversationTarget: (link: HTMLAnchorElement) => QuickSaveTarget | null
  getConversationTitleFromLink: (link: HTMLAnchorElement) => string
  isSameConversation: (target: QuickSaveTarget) => boolean
  isCurrentConversation: (conversationKey: string) => boolean
  navigateToConversation: (_link: HTMLAnchorElement, target: QuickSaveTarget) => Promise<boolean>
}

interface ConversationTurn {
  role: 'Human' | 'Assistant'
  el: Element
}

const DEFAULT_POLL_INTERVAL_MS = 350
const DEFAULT_POLL_TIMEOUT_MS = 20_000

export const DEFAULT_INVALID_CONVERSATION_IDS: ReadonlySet<string> = new Set([
  '',
  'none',
  'null',
  'undefined',
  'new',
  'new_chat',
  'newchat',
])

export const DEFAULT_CONVERSATION_QUERY_PARAM_KEYS = [
  'conversationId',
  'conversation_id',
  'id',
] as const

function sortTurnsByDocumentOrder(turns: ConversationTurn[]): ConversationTurn[] {
  return turns.sort((a, b) => {
    const position = a.el.compareDocumentPosition(b.el)
    if (position & Node.DOCUMENT_POSITION_FOLLOWING) return -1
    if (position & Node.DOCUMENT_POSITION_PRECEDING) return 1
    return 0
  })
}

export function extractConversationBySelectors(
  turnSelectors: ConversationTurnSelector[],
  root: ParentNode = document
): string {
  const turns: ConversationTurn[] = []

  for (const turnSelector of turnSelectors) {
    const nodes = root.querySelectorAll(turnSelector.selector)
    nodes.forEach((el) => {
      turns.push({
        role: turnSelector.role,
        el,
      })
    })
  }

  const seen = new Set<Element>()
  const orderedTurns = sortTurnsByDocumentOrder(turns).filter((turn) => {
    if (seen.has(turn.el)) return false
    seen.add(turn.el)
    return true
  })

  const messages: string[] = []
  const captured = new Map<Element, { role: ConversationTurn['role']; content: string }>()
  for (const { role, el } of orderedTurns) {
    const content = normalizeText((el as HTMLElement).innerText || el.textContent || '')
    if (!content) continue
    // A provider's fallback selector can match both a turn wrapper and
    // its text container. Suppress only the same text under a captured ancestor
    // of the same role, not a repeated message elsewhere in the transcript.
    let duplicate = false
    for (let parent = el.parentElement; parent; parent = parent.parentElement) {
      const ancestor = captured.get(parent)
      if (ancestor?.role === role && ancestor.content === content) {
        duplicate = true
        break
      }
    }
    if (duplicate) continue
    captured.set(el, { role, content })
    messages.push(`${role}: ${content}`)
  }

  return messages.join('\n\n')
}

export async function waitForConversationExtraction(
  extractConversation: () => string,
  options?: {
    timeoutMs?: number
    intervalMs?: number
    stableForMs?: number
    validation?: CaptureValidation
  }
): Promise<string | null> {
  const timeoutMs = options?.timeoutMs ?? DEFAULT_POLL_TIMEOUT_MS
  const intervalMs = options?.intervalMs ?? DEFAULT_POLL_INTERVAL_MS
  const stableForMs = options?.stableForMs ?? 1_200
  const startedAt = Date.now()
  let latestContent = ''
  let longestContent = ''
  let stableSince = 0

  while (Date.now() - startedAt <= timeoutMs) {
    assertCurrentCapture(options?.validation)
    const content = extractConversation()
    const staleContent = options?.validation?.previousContentFingerprint === contentFingerprint(content)
    if (content && !staleContent) {
      if (content.length > longestContent.length) {
        longestContent = content
      }
      if (content !== latestContent) {
        latestContent = content
        stableSince = Date.now()
      } else if (stableSince > 0 && Date.now() - stableSince >= stableForMs) {
        assertCurrentCapture(options?.validation)
        return content
      }
    } else {
      latestContent = ''
      longestContent = ''
      stableSince = 0
    }
    await delay(intervalMs)
  }

  assertCurrentCapture(options?.validation)
  // A bound capture must confirm stable target content, not accept whichever
  // conversation happened to produce the longest text before the deadline.
  if (options?.validation) return null
  if (longestContent) return longestContent
  if (latestContent) return latestContent
  return null
}

export function getNormalizedConversationTitleFromLink(
  link: HTMLAnchorElement,
  fallbackTitle: string
): string {
  const clone = link.cloneNode(true) as HTMLElement
  clone.querySelectorAll('.refine-quick-save-btn').forEach((button) => button.remove())
  const title = normalizeText(clone.textContent || '')
  return title || fallbackTitle
}

export function normalizeConversationId(
  rawId: string | null | undefined,
  invalidIds: ReadonlySet<string>
): string | null {
  if (!rawId) return null

  let decoded = rawId
  try {
    decoded = decodeURIComponent(rawId)
  } catch {
    decoded = rawId
  }

  const normalized = decoded.trim()
  if (!normalized) return null
  if (invalidIds.has(normalized.toLowerCase())) return null
  return normalized
}

export function resolveConversationPathKey(
  pathname: string,
  patterns: RegExp[],
  invalidIds: ReadonlySet<string> = DEFAULT_INVALID_CONVERSATION_IDS
): string | null {
  for (const pattern of patterns) {
    const matched = pathname.match(pattern)
    if (!matched) continue
    const normalized = normalizeConversationId(matched[1], invalidIds)
    if (normalized) return `path:${normalized}`
  }
  return null
}

export function resolveConversationQueryKey(
  searchParams: URLSearchParams,
  keys: readonly string[],
  invalidIds: ReadonlySet<string> = DEFAULT_INVALID_CONVERSATION_IDS
): string | null {
  for (const key of keys) {
    const value = searchParams.get(key)
    const normalized = normalizeConversationId(value, invalidIds)
    if (normalized) return `query:${normalized}`
  }
  return null
}

export function resolveQuickSaveTargetFromLink(
  link: HTMLAnchorElement,
  getConversationKey: (rawUrl: string) => string | null
): QuickSaveTarget | null {
  const href = link.getAttribute('href')
  if (!href) return null

  try {
    const resolved = new URL(href, link.baseURI)
    if (resolved.origin !== window.location.origin) return null

    const conversationKey = getConversationKey(resolved.toString())
    if (!conversationKey) return null

    return {
      url: resolved.toString(),
      conversationKey,
    }
  } catch {
    return null
  }
}

export function isSameConversationByKeyResolver(
  target: QuickSaveTarget,
  getConversationKey: (rawUrl: string) => string | null
): boolean {
  const currentKey = getConversationKey(window.location.href)
  return !!currentKey && currentKey === target.conversationKey
}

export function isCurrentConversationByKeyResolver(
  conversationKey: string,
  getConversationKey: (rawUrl: string) => string | null
): boolean {
  const currentKey = getConversationKey(window.location.href)
  return !!currentKey && currentKey === conversationKey
}

export async function navigateToQuickSaveTarget(target: QuickSaveTarget): Promise<boolean> {
  try {
    window.location.assign(target.url)
    return true
  } catch {
    return false
  }
}

export function createStandardQuickSaveResolvers(options: {
  getConversationKey: (rawUrl: string) => string | null
  fallbackTitle: string
}): StandardQuickSaveResolvers {
  return {
    resolveConversationTarget: (link) => resolveQuickSaveTargetFromLink(link, options.getConversationKey),
    getConversationTitleFromLink: (link) =>
      getNormalizedConversationTitleFromLink(link, document.title || options.fallbackTitle),
    isSameConversation: (target) => isSameConversationByKeyResolver(target, options.getConversationKey),
    isCurrentConversation: (conversationKey) =>
      isCurrentConversationByKeyResolver(conversationKey, options.getConversationKey),
    navigateToConversation: (_link, target) => navigateToQuickSaveTarget(target),
  }
}
