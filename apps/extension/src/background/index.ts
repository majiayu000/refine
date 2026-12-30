/**
 * Background Service Worker
 *
 * 处理后台任务与云端同步（不依赖本地桌面端服务）
 */

import {
  checkCloudHealth,
  fetchCloudTotalItems,
  fetchQuotaStatus,
  fetchRecommendations,
  type QuotaStatusResponse,
  trackEvent,
  uploadConversation,
} from '../lib/api'
import {
  discoverCloudApiBase,
  API_TOKEN_STORAGE_KEY,
  OUTBOX_FLUSH_ALARM,
  OUTBOX_FLUSH_INTERVAL_MINUTES,
  RESET_DAILY_STATS_ALARM,
  RESET_DAILY_STATS_INTERVAL_MINUTES,
  RETRY_BASE_DELAY_MS,
  RETRY_MAX_DELAY_MS,
} from '../lib/config'
import { OutboxRuntime, type OutboxSnapshot } from '../lib/outbox-runtime'
import { setOutboxFields } from '../lib/outbox-storage'
import { createInvalidationGuard } from '../lib/invalidation-guard'
import { CONTENT_EVENT_ACTION, validateContentEvent } from '../lib/content-events'
import type {
  ConversationPayload,
  ExtensionStats,
  OutboxItem,
  SyncState,
  SyncStatus,
} from '../lib/types'

const STATS_KEY = 'stats'
const OUTBOX_KEY = 'outbox'
const SYNC_STATE_KEY = 'syncState'
const SYNCING_RECOVERY_STALE_MS = 60_000
const CLOUD_STATUS_CACHE_TTL_MS = 60_000

const DEFAULT_STATS: ExtensionStats = {
  totalItems: 0,
  todayExtracted: 0,
}

const DEFAULT_SYNC_STATE: SyncState = {}

let cloudStatusCache: CloudStatusCache | null = null
const cloudStatusGuard = createInvalidationGuard()

interface CloudStatusCache {
  updatedAt: number
  cloudHealthy: boolean
  remoteTotalItems: number | null
  quota: QuotaStatusResponse | null
}

interface EnqueueMessage {
  action: 'enqueueExtractedConversation'
  payload: ConversationPayload
}

interface EnqueueConversationResult {
  queued: boolean
  id?: string
  message?: string
}

interface GetSyncStatusMessage {
  action: 'getSyncStatus'
}

interface ForceSyncMessage {
  action: 'forceSync'
}

interface FetchRecommendationsMessage {
  action: 'fetchRecommendations'
  query: string
  options?: {
    limit?: number
    timeoutMs?: number
  }
}

interface TokenChangedMessage {
  action: 'tokenChanged'
}

interface ContentEventMessage {
  action: typeof CONTENT_EVENT_ACTION
  event: unknown
  tabId?: number
}

type BackgroundMessage =
  | EnqueueMessage
  | GetSyncStatusMessage
  | ForceSyncMessage
  | FetchRecommendationsMessage
  | TokenChangedMessage
  | ContentEventMessage

async function buildSyncStatus(snapshot: OutboxSnapshot): Promise<SyncStatus> {
  const counts = {
    pending: 0,
    syncing: 0,
    failed: 0,
    sent: 0,
  }

  for (const item of snapshot.outbox) {
    counts[item.status] += 1
  }

  return {
    ...counts,
    lastError: snapshot.syncState.lastError,
    lastSyncedAt: snapshot.syncState.lastSyncedAt,
    lastAcceptedConversationId: snapshot.syncState.lastAcceptedConversationId,
    lastAcceptedJobId: snapshot.syncState.lastAcceptedJobId,
    lastRemoteStatus: snapshot.syncState.lastRemoteStatus,
    apiBase: await discoverCloudApiBase(),
  }
}

async function loadSnapshot(): Promise<OutboxSnapshot> {
  const result = await chrome.storage.local.get([STATS_KEY, OUTBOX_KEY, SYNC_STATE_KEY])
  return {
    stats: (result[STATS_KEY] as ExtensionStats | undefined) || { ...DEFAULT_STATS },
    outbox: (result[OUTBOX_KEY] as OutboxItem[] | undefined) || [],
    syncState: (result[SYNC_STATE_KEY] as SyncState | undefined) || { ...DEFAULT_SYNC_STATE },
  }
}

async function saveSnapshot(snapshot: OutboxSnapshot): Promise<void> {
  await setOutboxFields(chrome.storage.local, {
    [STATS_KEY]: snapshot.stats,
    [OUTBOX_KEY]: snapshot.outbox,
    [SYNC_STATE_KEY]: snapshot.syncState,
  })
}

const outboxRuntime = new OutboxRuntime({
  storage: { load: loadSnapshot, save: saveSnapshot },
  upload: (item, signal) => uploadConversation(item, { signal }),
  retryBaseDelayMs: RETRY_BASE_DELAY_MS,
  retryMaxDelayMs: RETRY_MAX_DELAY_MS,
  syncingRecoveryStaleMs: SYNCING_RECOVERY_STALE_MS,
  onSynced(item, result) {
    void trackEvent({
      event_name: 'conversation_synced',
      source: item.payload.source,
      properties: {
        provider: item.payload.source,
        outbox_item_id: item.id,
        remote_conversation_id: result.conversationId || null,
        attempt_count: item.attemptCount,
      },
      occurred_at: new Date().toISOString(),
    })
  },
})

async function initializeStorage(): Promise<void> {
  await outboxRuntime.initialize()
}

async function getCloudStatusWithCache(): Promise<{
  cloudHealthy: boolean
  remoteTotalItems: number | null
  quota: QuotaStatusResponse | null
}> {
  const now = Date.now()
  if (cloudStatusCache && now - cloudStatusCache.updatedAt < CLOUD_STATUS_CACHE_TTL_MS) {
    return {
      cloudHealthy: cloudStatusCache.cloudHealthy,
      remoteTotalItems: cloudStatusCache.remoteTotalItems,
      quota: cloudStatusCache.quota,
    }
  }

  const cacheGeneration = cloudStatusGuard.snapshot()

  const healthReachable = await checkCloudHealth()
  let cloudHealthy = false
  let remoteTotalItems: number | null = null
  let quota: QuotaStatusResponse | null = null
  if (healthReachable) {
    ;[remoteTotalItems, quota] = await Promise.all([
      fetchCloudTotalItems(),
      fetchQuotaStatus(),
    ])
    cloudHealthy = remoteTotalItems !== null
  }

  if (cloudStatusGuard.isCurrent(cacheGeneration)) {
    cloudStatusCache = {
      updatedAt: now,
      cloudHealthy,
      remoteTotalItems,
      quota,
    }
  }

  return {
    cloudHealthy,
    remoteTotalItems,
    quota,
  }
}

async function resetDailyStats(): Promise<void> {
  await outboxRuntime.resetDailyStats()
}

async function enqueueConversation(payload: ConversationPayload): Promise<EnqueueConversationResult> {
  // Local acceptance is durable before any network, quota or authentication work.
  // The server enforces quota during upload; refusals remain retryable outbox items.
  const item = await outboxRuntime.enqueue(payload)

  void trackEvent({
    event_name: 'conversation_extracted',
    source: payload.source,
    properties: {
      provider: payload.source,
      has_title: typeof payload.title === 'string' && payload.title.length > 0,
      content_length: payload.content.length,
    },
    occurred_at: new Date().toISOString(),
  })

  void flushOutbox()

  return {
    queued: true,
    id: item.id,
  }
}

async function flushOutboxNow(): Promise<void> {
  await outboxRuntime.requestFlush(false)
}

async function flushOutbox(): Promise<void> {
  return flushOutboxWith({ forceRetry: false })
}

async function flushOutboxWith(options: { forceRetry: boolean }): Promise<void> {
  return outboxRuntime.requestFlush(options.forceRetry)
}

async function ensureAlarms(): Promise<void> {
  await chrome.alarms.create(OUTBOX_FLUSH_ALARM, {
    periodInMinutes: OUTBOX_FLUSH_INTERVAL_MINUTES,
  })
  await chrome.alarms.create(RESET_DAILY_STATS_ALARM, {
    periodInMinutes: RESET_DAILY_STATS_INTERVAL_MINUTES,
  })
}

async function bootstrap(): Promise<void> {
  await initializeStorage()
  await ensureAlarms()
  void flushOutbox()
}

chrome.runtime.onInstalled.addListener(() => {
  console.log('Refine extension installed')
  void bootstrap()
})

chrome.runtime.onStartup?.addListener(() => {
  void bootstrap()
})

void bootstrap()

chrome.runtime.onMessage.addListener((message: BackgroundMessage, sender, sendResponse) => {
  if (message.action === CONTENT_EVENT_ACTION) {
    const senderIsPopup = sender.id === chrome.runtime.id &&
      sender.url?.startsWith(chrome.runtime.getURL(''))
    const sourceUrl = senderIsPopup && typeof message.tabId === 'number'
      ? chrome.tabs.get(message.tabId).then((tab) => tab.url || '')
      : Promise.resolve(sender.url || sender.tab?.url || '')
    sourceUrl.then((url) => {
      const event = sender.id === chrome.runtime.id ? validateContentEvent(message.event, url) : null
      return event ? trackEvent(event) : false
    }).then((ok) => sendResponse({ ok })).catch(() => sendResponse({ ok: false }))
    return true
  }

  if (message.action === 'enqueueExtractedConversation') {
    enqueueConversation(message.payload)
      .then((result) => {
        sendResponse(result)
      })
      .catch((error: unknown) => {
        sendResponse({
          queued: false,
          message: error instanceof Error ? error.message : String(error),
        })
      })
    return true
  }

  if (message.action === 'getSyncStatus') {
    loadSnapshot()
      .then(async (snapshot) => {
        const cloud = await getCloudStatusWithCache()
        sendResponse({
          cloudHealthy: cloud.cloudHealthy,
          status: await buildSyncStatus(snapshot),
          remoteTotalItems: cloud.remoteTotalItems ?? undefined,
          quota: cloud.quota ?? undefined,
        })
      })
      .catch(async (error: unknown) => {
        sendResponse({
          cloudHealthy: false,
          status: {
            pending: 0,
            syncing: 0,
            failed: 0,
            sent: 0,
            apiBase: await discoverCloudApiBase(),
            lastError: error instanceof Error ? error.message : String(error),
          },
        })
      })
    return true
  }

  if (message.action === 'forceSync') {
    flushOutboxWith({ forceRetry: true })
      .then(async () => {
        const snapshot = await loadSnapshot()
        sendResponse({
          ok: true,
          status: await buildSyncStatus(snapshot),
        })
      })
      .catch((error: unknown) => {
        sendResponse({
          ok: false,
          message: error instanceof Error ? error.message : String(error),
        })
      })
    return true
  }

  if (message.action === 'fetchRecommendations') {
    fetchRecommendations(message.query, message.options)
      .then((result) => {
        sendResponse(result)
      })
      .catch(() => {
        sendResponse(null)
      })
    return true
  }

  if (message.action === 'tokenChanged') {
    cloudStatusGuard.invalidate()
    cloudStatusCache = null
    flushOutboxWith({ forceRetry: true })
      .then(() => sendResponse({ ok: true }))
      .catch((error: unknown) => {
        sendResponse({
          ok: false,
          message: error instanceof Error ? error.message : String(error),
        })
      })
    return true
  }

  return false
})

chrome.storage.onChanged.addListener((changes, areaName) => {
  if (areaName === 'local' && changes[API_TOKEN_STORAGE_KEY]) {
    cloudStatusGuard.invalidate()
    cloudStatusCache = null
  }
})

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === RESET_DAILY_STATS_ALARM) {
    void resetDailyStats()
    return
  }

  if (alarm.name === OUTBOX_FLUSH_ALARM) {
    void flushOutbox()
  }
})

export {}
