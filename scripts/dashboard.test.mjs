import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { setImmediate as flush } from 'node:timers/promises'
import { runInNewContext } from 'node:vm'

const html = readFileSync(new URL('../apps/server/src/dashboard.html', import.meta.url), 'utf8')
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1]

function dashboard() {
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
      if (path.startsWith('/v1/conversations?') || path.startsWith('/v1/events/summary?')) {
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

test('IME confirmation leaves a pending search intact until the next ordinary Enter', async () => {
  for (const marker of [{ isComposing: true }, { isComposing: false, keyCode: 229 }]) {
    const { ui, requests } = dashboard()
    await requests[0].reply(page('initial'))
    ui.searchInput.value = 'old'
    ui.searchBtn.click()
    ui.searchInput.value = 'zhishi'
    let prevented = 0
    const enter = { key: 'Enter', preventDefault() { prevented++ } }
    ui.searchInput.keydown({ ...enter, ...marker })
    assert.equal(prevented, 0)
    assert.equal(requests.length, 2)
    assert.equal(requests[1].signal.aborted, false)

    ui.searchInput.value = ' 知识 '
    ui.searchInput.keydown(enter)
    assert.equal(prevented, 1)
    assert.equal(requests.length, 3)
    assert.equal(requests[1].signal.aborted, true)
    assert.equal(requests[2].path, '/v1/search?q=%E7%9F%A5%E8%AF%86&limit=100')
    await requests[2].reply(page('committed'))
    await requests[1].reply(page('obsolete'))
    assert.match(ui.list.innerHTML, /<h3>committed<\/h3>/)
    assert.doesNotMatch(ui.list.innerHTML, /obsolete/)
  }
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
