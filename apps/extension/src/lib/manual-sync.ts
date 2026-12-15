// A flush acknowledgement describes the request, not the delivery of each row.
export async function manualSyncError(
  send: () => Promise<unknown>,
): Promise<string> {
  let reply: unknown
  try {
    reply = await send()
  } catch {
    reply = null
  }
  if (reply && typeof reply === 'object' && 'ok' in reply) {
    if (reply.ok === true) return ''
    if (reply.ok === false) return '上次手动同步请求出错，请核对队列状态后重试。'
  }
  return '未收到手动同步确认，请先核对队列状态再决定是否重试。'
}
