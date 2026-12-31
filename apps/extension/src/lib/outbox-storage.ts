interface OutboxFieldStorage {
  set(values: Record<string, unknown>): Promise<void>
  getBytesInUse(key: string): Promise<number>
}

export async function setOutboxFields(storage: OutboxFieldStorage, fields: Record<string, unknown>): Promise<void> {
  try {
    await storage.set(fields)
  } catch (error) {
    if (!(error instanceof Error) ||
        (error.message !== 'QUOTA_BYTES quota exceeded' && error.message !== 'Resource::kQuotaBytes quota exceeded')) throw error
    // An earlier capture may still own a full-size optional preview. Replace
    // it only as part of a successful write, never delete it before retrying.
    const previewBytes = await storage.getBytesInUse('lastExtracted').catch(() => 0)
    if (!previewBytes) throw error
    await storage.set({ ...fields, lastExtracted: null })
  }
}
