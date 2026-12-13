export type ConversationSource = 'chatgpt' | 'claude' | 'gemini' | 'grok'

export interface ConversationPayload {
  content: string
  url: string
  source: ConversationSource
  title?: string
  capturedAt: number
}

export interface OutboxItem {
  id: string
  idempotencyKey: string
  payload: ConversationPayload
  status: 'pending' | 'syncing' | 'failed' | 'sent'
  attemptCount: number
  nextAttemptAt: number
  lastError?: string
  remoteConversationId?: string
  remoteJobId?: string
  remoteStatus?: string
  syncLeaseId?: string
  createdAt: number
  updatedAt: number
}

export interface ExtensionStats {
  totalItems: number
  todayExtracted: number
  todayDate?: string
}

export interface SyncState {
  lastError?: string
  lastSyncedAt?: number
  lastAcceptedConversationId?: string
  lastAcceptedJobId?: string
  lastRemoteStatus?: string
}

export interface SyncStatus {
  pending: number
  syncing: number
  failed: number
  sent: number
  lastError?: string
  lastSyncedAt?: number
  apiBase: string
  lastAcceptedConversationId?: string
  lastAcceptedJobId?: string
  lastRemoteStatus?: string
}
