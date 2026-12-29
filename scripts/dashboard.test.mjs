import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { setImmediate as flush } from 'node:timers/promises'
import { runInNewContext } from 'node:vm'

const html = readFileSync(new URL('../apps/server/src/dashboard.html', import.meta.url), 'utf8')
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1]

const zeroCounts = {
  conversation_extracted: 0,
  conversation_synced: 0,
  recommendation_exposed: 0,
  recommendation_clicked: 0,
  knowledge_reused: 0,
}

function dashboard({ holdConversations = false, holdFunnel = false } = {}) {
  class Element {
    style = {}
    value = ''
    addEventListener(event, handler) { this[event] = handler }
    set textContent(value) { this.innerHTML = value }
    get textContent() { return this.innerHTML }
  }
  const ui = Object.fromEntries([...html.matchAll(/\bid="(\w+)"/g)].map(([, id]) => [id, new Element()]))
  const requests = []
  runInNewContext(script, {
    AbortController,
    HTMLElement: Element,
    document: { getElementById: id => ui[id], createElement: () => new Element() },
    localStorage: { getItem: () => null },
    fetch(path, { signal }) {
      if ((!holdConversations && path.startsWith('/v1/conversations?')) || (!holdFunnel && path.startsWith('/v1/events/summary?'))) {
        return Promise.resolve({ ok: true, json: async () => path.startsWith('/v1/conversations?')
          ? { success: true, conversations: [], total: 0, next_cursor: null } : { success: true, counts: zeroCounts } })
      }
      // Allow even an aborted response to finish, as if it had already reached the page.
      return new Promise((resolve, reject) => requests.push({
        path, signal,
        async reply(data, status = 200) {
          resolve({ ok: status === 200, status, json: async () => data })
          await flush()
        },
        async fail() { reject(new Error('offline')); await flush() },
      }))
    },
  })
  return { ui, requests, Element }
}

const page = (title, next = null) => ({
  items: [{ id: title, title }], total: next == null ? 1 : 2, next_cursor: next,
})

test('Enter during startup supersedes the first page, even if that page finishes last', async () => {
  const { ui, requests } = dashboard()
  ui.searchInput.value = '  C++ 示例  '
  ui.searchInput.keydown({ key: 'Enter', preventDefault() {} })
  assert.equal(requests[1]?.path, '/v1/search?q=C%2B%2B%20%E7%A4%BA%E4%BE%8B&limit=100')
  assert.equal(requests[0].signal.aborted, true)
  await requests[1].reply(page('match'))
  await requests[0].reply(page('stale', 1))
  assert.match(ui.list.innerHTML, /<h3>match<\/h3>/)
  assert.doesNotMatch(ui.list.innerHTML, /stale/)
  assert.equal(ui.moreBtn.style.display, 'none')
  assert.match(ui.statPill.textContent, /知识 1\/1/)
})

test('an older rejection cannot settle a newer search or leave an empty result loading', async () => {
  const { ui, requests } = dashboard()
  await requests[0].reply(page('first'))
  for (const query of ['old', 'new']) {
    ui.searchInput.value = query
    ui.searchBtn.click()
  }
  assert.equal(requests[2]?.path, '/v1/search?q=new&limit=100')
  await requests[1].fail()
  assert.equal(ui.statPill.textContent, '加载中')
  assert.match(ui.list.innerHTML, /skeleton/)
  assert.equal(ui.notice.className, 'notice')
  await requests[2].reply({ items: [] })
  assert.match(ui.list.innerHTML, /暂无搜索结果/)
  assert.match(ui.notice.textContent, /0\/0/)
})

test('clear restores paging; a refresh supersedes pagination without appending stale rows', async () => {
  const { ui, requests } = dashboard()
  await requests[0].reply(page('first'))
  ui.searchInput.value = 'old'
  ui.searchBtn.click()
  ui.clearBtn.click()
  assert.equal(requests[2]?.path, '/v1/items?cursor=0&limit=30')
  await requests[2].reply(page('fresh', 1))
  await requests[1].reply({}, 401)
  assert.equal(ui.notice.className, 'notice')
  assert.equal(ui.moreBtn.style.display, 'inline-block')
  ui.moreBtn.click()
  ui.moreBtn.click()
  assert.equal(requests.length, 4)
  assert.equal(requests[3].path, '/v1/items?cursor=1&limit=30')
  ui.refreshBtn.click()
  assert.equal(requests[4]?.path, '/v1/items?cursor=0&limit=30')
  await requests[4].reply(page('latest'))
  await requests[3].reply(page('obsolete'))
  assert.match(ui.list.innerHTML, /<h3>latest<\/h3>/)
  assert.doesNotMatch(ui.list.innerHTML, /obsolete|fresh/)
})

test('a current page error stays visible and retry appends to the retained list', async () => {
  const { ui, requests } = dashboard()
  await requests[0].reply(page('first', 1))
  ui.moreBtn.click()
  await requests[1].reply({ message: 'try again' }, 500)
  assert.equal(ui.notice.textContent, 'try again')
  assert.equal(ui.moreBtn.disabled, false)
  ui.moreBtn.click()
  assert.equal(requests[2].path, requests[1].path)
  await requests[2].reply({ ...page('second'), total: 2 })
  assert.match(ui.list.innerHTML, /first[\s\S]*second/)
  assert.match(ui.notice.textContent, /2\/2/)
  assert.equal(ui.notice.className, 'notice')
})

const captured = (id, next_cursor = null) => ({
  conversations: [{ id, title: id, status: 'captured' }], total: next_cursor === null ? 1 : 2, next_cursor,
})

test('refreshing captured conversations supersedes a pending first load and ignores its late error', async () => {
  const { ui, requests } = dashboard({ holdConversations: true })
  const [initial, items] = requests
  await items.reply(page('knowledge'))
  ui.refreshConvBtn.click()
  const refresh = requests[2]
  assert.equal(refresh?.path, '/v1/conversations?status=captured&cursor=0&limit=20')
  assert.equal(initial.signal.aborted, true)
  await refresh.reply(captured('current'))
  await initial.reply({ message: 'obsolete failure' }, 500)
  assert.match(ui.convList.innerHTML, /<h3>current<\/h3>/)
  assert.match(ui.statPill.textContent, /待总结 1\/1/)
  assert.notEqual(ui.notice.textContent, 'obsolete failure')
})

test('a queued summary reloads captured conversations even while loading another page', async () => {
  const { ui, requests, Element } = dashboard({ holdConversations: true })
  await requests[0].reply(captured('to-summarize', 1))
  await requests[1].reply(page('knowledge'))
  ui.convMoreBtn.click()
  ui.convMoreBtn.click()
  assert.equal(requests.length, 3)
  const more = requests[2]
  assert.equal(more.path, '/v1/conversations?status=captured&cursor=1&limit=20')

  const button = new Element()
  button.dataset = { action: 'summarize', conversationId: 'to-summarize' }
  ui.convList.click({ target: button })
  assert.equal(requests[3].path, '/v1/extraction-jobs')
  await requests[3].reply({ success: true })
  const refresh = requests[4]
  assert.equal(refresh?.path, '/v1/conversations?status=captured&cursor=0&limit=20')
  assert.equal(more.signal.aborted, true)
  await more.reply(captured('obsolete-page', 2))
  assert.match(ui.convList.innerHTML, /skeleton/)
  await refresh.reply({ conversations: [], total: 0, next_cursor: null })
  await requests[5].reply(page('knowledge'))
  assert.match(ui.convList.innerHTML, /没有待总结会话/)
  assert.doesNotMatch(ui.convList.innerHTML, /to-summarize|obsolete-page/)
  assert.match(ui.statPill.textContent, /待总结 0\/0/)
  assert.equal(ui.convMoreBtn.style.display, 'none')
})

test('a failed first captured page stays visibly unavailable after the knowledge search settles', async () => {
  const { ui, requests } = dashboard({ holdConversations: true })
  await requests[0].fail()
  await requests[1].reply(page('knowledge'))
  assert.match(ui.convList.innerHTML, /待总结会话加载失败/)
  assert.doesNotMatch(ui.convList.innerHTML, /没有待总结会话/)
  assert.match(ui.statPill.textContent, /待总结 未知/)

  ui.refreshConvBtn.click()
  assert.match(ui.convList.innerHTML, /skeleton/)
  await requests[2].reply({ conversations: [], total: 0, next_cursor: null })
  assert.match(ui.convList.innerHTML, /没有待总结会话/)
  assert.doesNotMatch(ui.convList.innerHTML, /加载失败/)
  assert.match(ui.statPill.textContent, /待总结 0\/0/)
})

test('a bad captured page keeps prior rows, the last known total and the retry cursor', async () => {
  const { ui, requests } = dashboard({ holdConversations: true })
  await requests[0].reply(captured('saved', 1))
  await requests[1].reply(page('knowledge'))
  ui.convMoreBtn.click()
  const failed = requests[2]
  await failed.reply({ success: true }) // A malformed page is not a confirmed empty page.
  assert.match(ui.convList.innerHTML, /<h3>saved<\/h3>/)
  assert.match(ui.convList.innerHTML, /待总结会话加载失败/)
  assert.match(ui.statPill.textContent, /待总结 1\/2/)
  assert.equal(ui.convMoreBtn.disabled, false)

  ui.convMoreBtn.click()
  assert.equal(requests[3]?.path, failed.path)
  await requests[3].reply({ ...captured('recovered'), total: 2 })
  assert.match(ui.convList.innerHTML, /saved[\s\S]*recovered/)
  assert.doesNotMatch(ui.convList.innerHTML, /加载失败/)
  assert.match(ui.statPill.textContent, /待总结 2\/2/)
})

test('a first-page failure is not an empty knowledge library, even after the other panel settles', async () => {
  const { ui, requests } = dashboard({ holdConversations: true })
  await requests[1].fail()
  await requests[0].reply(captured('captured'))
  assert.match(ui.list.innerHTML, /知识加载失败/)
  assert.doesNotMatch(ui.list.innerHTML, /还没有知识条目/)
  assert.match(ui.statPill.textContent, /知识 未知 · 待总结 1\/1/)

  ui.refreshBtn.click()
  await requests[2].reply({ success: true, items: [], total: 0, next_cursor: null })
  assert.match(ui.list.innerHTML, /还没有知识条目/)
  assert.doesNotMatch(ui.list.innerHTML, /知识加载失败/)
  assert.match(ui.statPill.textContent, /知识 0\/0/)
})

test('a rejected search stays distinct from a successful search with zero matches', async () => {
  const { ui, requests } = dashboard()
  await requests[0].reply(page('old'))
  ui.searchInput.value = 'new'
  ui.searchBtn.click()
  await requests[1].reply({ success: false, items: [], message: 'search failed' })
  assert.match(ui.list.innerHTML, /search failed/)
  assert.doesNotMatch(ui.list.innerHTML, /暂无搜索结果|<h3>old<\/h3>/)
  assert.match(ui.statPill.textContent, /知识 未知/)

  ui.searchBtn.click()
  await requests[2].reply({ success: true, items: [] })
  assert.match(ui.list.innerHTML, /暂无搜索结果/)
  assert.doesNotMatch(ui.list.innerHTML, /search failed/)
  assert.match(ui.statPill.textContent, /知识 0\/0/)
})

test('a malformed knowledge page preserves the rows, total and next cursor for retry', async () => {
  const { ui, requests } = dashboard()
  await requests[0].reply(page('first', 1))
  ui.moreBtn.click()
  await requests[1].reply({ success: true })
  assert.match(ui.list.innerHTML, /<h3>first<\/h3>/)
  assert.match(ui.list.innerHTML, /知识加载失败/)
  assert.match(ui.statPill.textContent, /知识 1\/2/)
  assert.equal(ui.moreBtn.style.display, 'inline-block')
  ui.moreBtn.click()
  assert.equal(requests[2].path, requests[1].path)
  await requests[2].reply({ ...page('second'), total: 2 })
  assert.match(ui.list.innerHTML, /first[\s\S]*second/)
  assert.doesNotMatch(ui.list.innerHTML, /知识加载失败/)
  assert.match(ui.statPill.textContent, /知识 2\/2/)
})

test('a zero funnel denominator is unmeasured, whereas zero conversions can be measured', async () => {
  const { ui, requests } = dashboard({ holdFunnel: true })
  await requests[0].reply({ success: true, counts: zeroCounts })
  assert.equal((ui.funnelPanel.innerHTML.match(/不适用（分母为 0）/g) || []).length, 3)
  assert.equal((ui.funnelPanel.innerHTML.match(/class="funnel-value">0</g) || []).length, 5)

  ui.refreshFunnelBtn.click()
  await requests.at(-1).reply({ success: true, counts: {
    ...zeroCounts, conversation_extracted: 4, recommendation_clicked: 4, knowledge_reused: 1,
  } })
  const panel = ui.funnelPanel.innerHTML
  assert.match(panel, /提取→同步 0%</)        // 0 of 4
  assert.match(panel, /曝光→点击 不适用（分母为 0）</) // 4 clicks, no exposures in the window
  assert.match(panel, /点击→复用 25%</)       // 1 of 4
})

test('an unavailable funnel stays unknown after other panels finish, until a verified retry', async () => {
  const { ui, requests } = dashboard({ holdFunnel: true })
  const [initial, items] = requests
  assert.equal(initial.path, '/v1/events/summary?days=7')
  await initial.reply({}, 401)
  await items.reply(page('knowledge'))
  assert.match(ui.funnelPanel.innerHTML, /role="alert"/)
  assert.match(ui.funnelPanel.innerHTML, /鉴权失败/)
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /funnel-value|0%/)

  ui.refreshFunnelBtn.click()
  assert.match(ui.funnelPanel.innerHTML, /skeleton/)
  await requests[2].reply({ success: true, counts: zeroCounts })
  assert.equal((ui.funnelPanel.innerHTML.match(/class="funnel-value">0</g) || []).length, 5)
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /role="alert"/)
})

test('failed refresh hides obsolete funnel counts and partial or invalid summaries are not zeros', async () => {
  const { ui, requests } = dashboard({ holdFunnel: true })
  await requests[0].reply({ success: true, counts: { ...zeroCounts, conversation_extracted: 12 } })
  await requests[1].reply(page('knowledge'))
  assert.match(ui.funnelPanel.innerHTML, /class="funnel-value">12</)
  ui.refreshFunnelBtn.click()
  await requests.at(-1).fail()
  assert.match(ui.funnelPanel.innerHTML, /role="alert"/)
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /funnel-value/)

  for (const counts of [undefined, {}, { ...zeroCounts, knowledge_reused: -1 },
    { ...zeroCounts, knowledge_reused: '2' }, { ...zeroCounts, knowledge_reused: 1.5 }]) {
    ui.refreshFunnelBtn.click()
    await requests.at(-1).reply({ success: true, counts })
    assert.match(ui.funnelPanel.innerHTML, /role="alert"/)
    assert.doesNotMatch(ui.funnelPanel.innerHTML, /funnel-value/)
  }
  ui.refreshFunnelBtn.click()
  await requests.at(-1).reply({ success: true, counts: { ...zeroCounts, recommendation_clicked: 3 } })
  assert.match(ui.funnelPanel.innerHTML, /class="funnel-value">3</)
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /role="alert"|class="funnel-value">12</)
})

for (const { key, limit, label, list, more, refresh } of [
  { key: 'items', limit: 30, label: '知识', list: 'list', more: 'moreBtn', refresh: 'refreshBtn' },
  { key: 'conversations', limit: 20, label: '待总结', list: 'convList', more: 'convMoreBtn', refresh: 'refreshConvBtn' },
]) {
  test(`overlapping ${key} pages count distinct rows and keep the server cursor`, async () => {
    const { ui, requests } = dashboard({ holdConversations: key === 'conversations' })
    const initial = Array.from({ length: limit * 2 }, (_, i) => ({ id: String(i), title: `row-${i}` }))
    const live = [{ id: 'new', title: 'new arrival' }, ...initial]
    live[limit] = { ...live[limit], title: 'updated boundary row' }
    const reply = (rows, total, next_cursor) => ({ [key]: rows, total, next_cursor })
    if (key === 'conversations') await requests[1].reply(page('knowledge'))
    await requests[0].reply(reply(initial.slice(0, limit), initial.length, limit))
    ui[more].click()
    await requests.at(-1).reply(reply(live.slice(limit, limit * 2), live.length, limit * 2))
    const titles = () => [...ui[list].innerHTML.matchAll(/<h3>([^<]+)<\/h3>/g)].map(match => match[1])
    const visible = live.slice(1, limit * 2).map(row => row.title)
    assert.deepEqual(titles(), visible)
    assert.ok(ui.statPill.textContent.includes(`${label} ${visible.length}/${live.length}`))
    ui[more].click()
    assert.ok(requests.at(-1).path.endsWith(`cursor=${limit * 2}&limit=${limit}`))
    await requests.at(-1).reply(reply(live.slice(limit * 2), live.length, null))
    assert.deepEqual(titles(), live.slice(1).map(row => row.title))
    assert.equal(ui[more].style.display, 'none')

    ui[refresh].click()
    await requests.at(-1).reply(reply(live.slice(0, limit), live.length, limit))
    assert.deepEqual(titles(), live.slice(0, limit).map(row => row.title))
  })
}
