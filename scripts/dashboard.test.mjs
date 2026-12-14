import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { setImmediate as flush } from 'node:timers/promises'
import { runInNewContext } from 'node:vm'

const html = readFileSync(new URL('../apps/server/src/dashboard.html', import.meta.url), 'utf8')
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1]

const summary = scale => ({
  success: true,
  counts: {
    conversation_extracted: 10 * scale, conversation_synced: 8 * scale,
    recommendation_exposed: 6 * scale, recommendation_clicked: 4 * scale,
    knowledge_reused: 2 * scale,
  },
})

function dashboard({ deferFunnel = false } = {}) {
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
    document: { getElementById: id => ui[id], createElement: () => new Element() },
    localStorage: { getItem: () => null },
    fetch(path, { signal }) {
      if (!deferFunnel && path.startsWith('/v1/events/summary?')) {
        return Promise.resolve({ ok: true, json: async () => summary(0) })
      }
      if (path.startsWith('/v1/conversations?')) {
        return Promise.resolve({ ok: true, json: async () => ({ success: true }) })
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
  return { ui, requests }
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

const funnelValues = ui =>
  [...ui.funnelPanel.innerHTML.matchAll(/class="funnel-value">(\d+)<\/p>/g)].map(match => Number(match[1]))

test('an unavailable funnel is not five zeroes, even after the items request succeeds', async () => {
  const { ui, requests } = dashboard({ deferFunnel: true })
  const [funnel, items] = requests
  assert.equal(funnel.path, '/v1/events/summary?days=7')
  assert.match(ui.funnelPanel.innerHTML, /skeleton/)
  await funnel.fail()
  await items.reply(page('first'))
  assert.match(ui.notice.textContent, /已加载 1\/1/)
  assert.match(ui.funnelPanel.innerHTML, /加载漏斗失败/)
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /funnel-value|上次/)

  ui.refreshFunnelBtn.click()
  ui.refreshFunnelBtn.click()
  assert.equal(requests.length, 3)
  assert.equal(requests[2].path, funnel.path)
  await requests[2].reply(summary(0))
  assert.deepEqual(funnelValues(ui), [0, 0, 0, 0, 0])
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /失败|上次/)
})

test('failed funnel refreshes label the last complete counts and leave item errors alone', async () => {
  const { ui, requests } = dashboard({ deferFunnel: true })
  await requests[0].reply(summary(1))
  await requests[1].reply({ message: 'items offline' }, 503)
  for (const [payload, status, reason] of [
    [{ message: 'summary offline' }, 503, /summary offline/],
    [{ success: false }, 401, /鉴权失败/],
    [{ success: true, counts: { conversation_extracted: 40 } }, 200, /加载漏斗失败/],
  ]) {
    ui.refreshFunnelBtn.click()
    await requests.at(-1).reply(payload, status)
    assert.match(ui.funnelPanel.innerHTML, reason)
    assert.match(ui.funnelPanel.innerHTML, /上次/)
    assert.deepEqual(funnelValues(ui), [10, 8, 6, 4, 2])
    assert.equal(ui.notice.textContent, 'items offline')
  }
  ui.refreshFunnelBtn.click()
  await requests.at(-1).reply(summary(2))
  assert.deepEqual(funnelValues(ui), [20, 16, 12, 8, 4])
  assert.doesNotMatch(ui.funnelPanel.innerHTML, /失败|上次/)
  assert.equal(ui.notice.textContent, 'items offline')
})
