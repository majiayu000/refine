import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { link, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { evaluateHits } from './eval_recommendations.mjs'

const positive = { kind: 'gold', relevantIds: ['postgres-isolation', 'postgres-locks'] }
test('same tag and type on an unrelated document is not a relevance hit', () => {
  const verdict = evaluateHits(positive, [{ id: 'sqlite-backup', item_type: 'knowledge', tags: ['database'] }], 5)
  assert.equal(verdict.top1, false)
  assert.equal(verdict.recall, 0)
  assert.equal(verdict.reciprocalRank, 0)
})
test('recall uses unique gold IDs and MRR uses the first relevant rank', () => {
  const verdict = evaluateHits(positive, [{ id: 'wrong' }, { id: 'postgres-locks' }, { id: 'postgres-locks' }], 5)
  assert.equal(verdict.recall, 0.5)
  assert.equal(verdict.reciprocalRank, 0.5)
  assert.equal(verdict.top3, true)
})
test('negative queries require empty results', () => {
  const negative = { kind: 'gold', relevantIds: [] }
  assert.equal(evaluateHits(negative, [], 5).correct, true)
  assert.equal(evaluateHits(negative, [{ id: 'wrong' }], 5).falsePositive, true)
})
test('results beyond requested k cannot count toward recall or rank', () => {
  const verdict = evaluateHits(positive, [{ id: 'wrong' }, { id: 'postgres-locks' }], 1)
  assert.equal(verdict.recall, 0)
  assert.equal(verdict.reciprocalRank, 0)
})
test('legacy type/tag expectations are explicitly metadata proxy only', () => {
  const verdict = evaluateHits({ kind: 'metadata_proxy', expectedType: 'knowledge', expectedTags: ['database'] }, [{ id: 'wrong', item_type: 'knowledge', tags: ['database'] }], 5)
  assert.equal(verdict.kind, 'metadata_proxy')
  assert.equal(verdict.top1, true)
  assert.equal(verdict.recall, undefined)
})

test('report hashes the original query bytes even if the dataset changes mid-run', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const original = '{"id":"a","query":"查找记录","relevant_ids":[]}\r\n'
  await writeFile(dataset, original)
  // No server: replace the file only once a query has actually been read.
  await writeFile(stub, `
    import { writeFile } from 'node:fs/promises'
    globalThis.fetch = async (url) => {
      if (new URL(url).searchParams.get('q') !== '查找记录') throw new Error('unexpected query')
      await writeFile(${JSON.stringify(dataset)}, '{"id":"b","query":"replacement"}')
      return { ok: true, json: async () => ({ success: true, items: [] }) }
    }
  `)
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  const stdout = execFileSync(process.execPath, ['--import', stub, cli,
    '--base-url', 'mock://fixture', '--dataset', dataset, '--out', out], { encoding: 'utf8' })
  const expected = createHash('sha256').update(original).digest('hex')
  assert.notEqual(await readFile(dataset, 'utf8'), original)
  assert.equal(JSON.parse(stdout.split('\nSaved report:')[0]).datasetSha256, expected)
  assert.ok((await readFile(out, 'utf8')).includes(`Dataset SHA-256: ${expected}`))
})

test('CLI rejects unsupported cutoffs without fetching or overwriting a report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-limit-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, '{"id":"q","query":"synthetic query","relevant_ids":[]}\n')
  await writeFile(out, 'previous report')
  await writeFile(stub, `globalThis.fetch = async () => {
    console.log('unexpected fetch')
    return { ok: true, json: async () => ({ success: true, items: [] }) }
  }`)
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const value of [[], ['0'], ['-1'], ['21'], ['3.5'], ['5items'], ['abc']]) {
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out, '--limit', ...value], { encoding: 'utf8' })
    assert.equal(run.status, 1, `--limit ${value.join(' ')} must fail`)
    assert.match(run.stderr, /--limit.*1.*20/)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
})

test('CLI measures and reports the supported cutoff used for the request', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-limit-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, '{"id":"q","query":"synthetic query","relevant_ids":["hit"]}\n')
  await writeFile(stub, `globalThis.fetch = async (url) => {
    const limit = Number(new URL(url).searchParams.get('limit'))
    const items = Array.from({ length: limit }, (_, i) => ({ id: i === limit - 1 ? 'hit' : 'miss' }))
    return { ok: true, json: async () => ({ success: true, items }) }
  }`)
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const [args, limit] of [[[], 5], [['--limit', '1'], 1], [['--limit', '20'], 20]]) {
    const stdout = execFileSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out, ...args], { encoding: 'utf8' })
    const summary = JSON.parse(stdout.split('\nSaved report:')[0])
    assert.equal(summary.limit, limit)
    assert.equal(summary.mrrAtK, 1 / limit)
    assert.ok((await readFile(out, 'utf8')).includes(`Recall@${limit}: 100.00%`))
  }
})

test('CLI preserves the query dataset when the report points to the same file', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-output-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const alias = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const input = '{"id":"synthetic","query":"sample query","relevant_ids":[]}\n'
  await writeFile(dataset, input)
  await link(dataset, alias)
  const outputs = [dataset, alias]
  const symbolic = join(dir, 'linked-report.md')
  try {
    await symlink(dataset, symbolic, 'file')
    outputs.push(symbolic)
  } catch (error) {
    if (process.platform !== 'win32' || error.code !== 'EPERM') throw error
  }
  await writeFile(stub, `globalThis.fetch = async () => {
    console.log('unexpected fetch')
    return { ok: true, json: async () => ({ success: true, items: [] }) }
  }`)
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const out of outputs) {
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out], { encoding: 'utf8' })
    assert.equal(run.status, 1)
    assert.match(run.stderr, /--out must not refer to the --dataset file/)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(dataset, 'utf8'), input)
  }
})

test('top-3 is unmeasured when the request cutoff is below three', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-top3-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, [
    { id: 'early', query: 'early', relevant_ids: ['first'] },
    { id: 'late', query: 'late', relevant_ids: ['third'] },
    { id: 'proxy', query: 'proxy', expected_type: 'knowledge' },
  ].map((row) => JSON.stringify(row)).join('\n'))
  await writeFile(stub, `globalThis.fetch = async (url) => {
    const limit = Number(new URL(url).searchParams.get('limit'))
    const items = [{ id: 'first' }, { id: 'second' }, { id: 'third', item_type: 'knowledge' }].slice(0, limit)
    return { ok: true, json: async () => ({ success: true, items }) }
  }`)
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const limit of [1, 2, 3]) {
    const stdout = execFileSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out, '--limit', String(limit)], { encoding: 'utf8' })
    const summary = JSON.parse(stdout.split('\nSaved report:')[0])
    const measured = limit >= 3
    assert.equal(summary.top1HitRate, 0.5)
    assert.equal(summary.recallAtK, measured ? 1 : 0.5)
    assert.equal(summary.top3HitRate, measured ? 1 : null)
    assert.equal(summary.metadataTop3Proxy, measured ? 1 : null)
    assert.deepEqual(summary.misses.map((sample) => sample.id), measured ? [] : ['late'])
    const report = await readFile(out, 'utf8')
    const display = measured ? '100.00%' : 'N/A (requires --limit >= 3)'
    assert.ok(report.includes(`Top-3 hit rate: ${display}`))
    assert.ok(report.includes(`Proxy top-3: ${display}`))
  }
})

test('CLI rejects invalid request timeouts before fetching or replacing the report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-timeout-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, '{"id":"q","query":"synthetic query","relevant_ids":[]}\n')
  await writeFile(out, 'previous report')
  await writeFile(stub, "globalThis.fetch = async () => { console.log('unexpected fetch'); return { ok: true, json: async () => ({ success: true, items: [] }) } }")
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const value of [[], ['0'], ['-1'], ['2.5'], ['100ms'], ['NaN'], ['2147483648']]) {
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out, '--timeout-ms', ...value], { encoding: 'utf8' })
    assert.equal(run.status, 1, 'unexpected success for --timeout-ms ' + value)
    assert.match(run.stderr, /--timeout-ms.*1.*2147483647/)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
})

test('CLI passes supported timeout boundaries and the default to the request timer', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-timeout-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, '{"id":"q","query":"synthetic query","relevant_ids":[]}\n')
  // Record the configured delay without waiting for a wall-clock deadline.
  await writeFile(stub, [
    'let delay',
    'globalThis.setTimeout = (_, ms) => { delay = ms; return 0 }',
    "globalThis.fetch = async () => { if (delay !== Number(process.env.FIXTURE_TIMEOUT)) throw new Error('unexpected delay: ' + delay); return { ok: true, json: async () => ({ success: true, items: [] }) } }",
  ].join('\n'))
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  for (const [args, expected] of [[[], 1500], [['--timeout-ms', '1'], 1], [['--timeout-ms', '2147483647'], 2147483647]]) {
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out, ...args], { encoding: 'utf8', env: { ...process.env, FIXTURE_TIMEOUT: String(expected) } })
    assert.equal(run.status, 0, run.stderr || run.stdout)
    assert.equal(JSON.parse(run.stdout.split('\nSaved report:')[0]).successRate, 1)
  }
})

test('CLI rejects unscorable or malformed proxy labels before querying or replacing a report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-proxy-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  await writeFile(out, 'previous report')
  await writeFile(stub, `globalThis.fetch = async () => {
    console.log('unexpected fetch')
    return { ok: true, json: async () => ({ success: true, items: [{ id: 'wrong', item_type: 'knowledge', tags: ['unrelated'] }] }) }
  }`)
  for (const [labels, diagnostic] of [
    [{}, /expected_type/], [{ relevant_id: ['misspelled'] }, /expected_type/],
    [{ expected_tags: ['database'] }, /expected_type/], [{ expected_type: '  ' }, /expected_type/],
    [{ expected_type: 7 }, /expected_type/],
    ...['database', null, [7], ['  ']].map((expected_tags) => [{ expected_type: 'knowledge', expected_tags }, /expected_tags/]),
  ]) {
    const rows = [{ id: 'valid', query: 'first query', relevant_ids: [] }, { id: 'invalid', query: 'second query', ...labels }]
    await writeFile(dataset, rows.map(row => JSON.stringify(row)).join('\n'))
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out], { encoding: 'utf8' })
    assert.equal(run.status, 1, JSON.stringify(labels))
    assert.match(run.stderr, diagnostic)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
})

test('CLI keeps valid type-only, tagged and exact-ID labels in separate denominators', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-proxy-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  const labels = [{ expected_type: 'knowledge' }, { expected_type: 'knowledge', expected_tags: [] },
    { expected_type: 'knowledge', expected_tags: ['DATABASE'] }, { expected_type: 'knowledge', expected_tags: ['unrelated'] },
    { relevant_ids: ['hit'] }, { relevant_ids: [] }]
  await writeFile(dataset, labels.map((row, i) => JSON.stringify({ query: 'query ' + i, ...row })).join('\n'))
  await writeFile(stub, `globalThis.fetch = async () => ({ ok: true, json: async () => ({
    success: true, items: [{ id: 'hit', item_type: 'knowledge', tags: ['database'] }]
  }) })`)
  const stdout = execFileSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
    '--dataset', dataset, '--out', out], { encoding: 'utf8' })
  const summary = JSON.parse(stdout.split('\nSaved report:')[0])
  assert.equal(summary.metadataProxyQueries, 4)
  assert.equal(summary.metadataTop1Proxy, 0.75)
  assert.equal(summary.goldPositiveQueries, 1)
  assert.equal(summary.top1HitRate, 1)
  assert.equal(summary.goldNegativeQueries, 1)
  assert.equal(summary.negativeFalsePositiveRate, 1)
})

test('CLI rejects unknown arguments and missing option values before touching a report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-args-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  await writeFile(dataset, '{"query":"synthetic","relevant_ids":[]}\n')
  await writeFile(out, 'previous report')
  await writeFile(stub, "globalThis.fetch = async () => { console.log('unexpected fetch'); throw new Error('unexpected fetch') }")
  const invalid = [
    [['--lmit', '3'], /Unexpected argument/], [['extra'], /Unexpected argument/],
    ...['--base-url', '--dataset', '--token', '--out'].flatMap(flag =>
      [[], [''], ['--help'], ['-h']].map(tail => [[flag, ...tail], new RegExp(flag + ' requires a value')])),
  ]
  for (const [args, diagnostic] of invalid) {
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--dataset', dataset, '--out', out, ...args],
      { cwd: dir, encoding: 'utf8' })
    assert.equal(run.status, 1, JSON.stringify(args))
    assert.match(run.stderr, diagnostic)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
})

test('CLI rejects non-string query text before fetching or overwriting a report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-query-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  await writeFile(out, 'previous report')
  await writeFile(stub, "globalThis.fetch = async () => { console.log('unexpected fetch'); return { ok: true, json: async () => ({ success: true, items: [] }) } }")
  for (const query of [{ text: 'nested' }, ['array'], 42, true, null]) {
    const rows = [{ query: 'first valid query', relevant_ids: [] }, { query, relevant_ids: [] }]
    await writeFile(dataset, rows.map(row => JSON.stringify(row)).join('\n'))
    const run = spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
      '--dataset', dataset, '--out', out], { encoding: 'utf8' })
    assert.equal(run.status, 1, JSON.stringify(query))
    assert.match(run.stderr, /line 2.*query must be a string/)
    assert.equal(run.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
})

test('CLI rejects malformed UTF-8 before fetching or replacing a report', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'refine-eval-utf8-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const dataset = join(dir, 'queries.jsonl')
  const out = join(dir, 'report.md')
  const stub = join(dir, 'fixture.mjs')
  const cli = fileURLToPath(new URL('./eval_recommendations.mjs', import.meta.url))
  const query = 'synthetic query �'
  await writeFile(stub, `globalThis.fetch = async (url) => {
    console.log('fetch: ' + new URL(url).searchParams.get('q'))
    return { ok: true, json: async () => ({ success: true, items: [] }) }
  }`)
  const run = () => spawnSync(process.execPath, ['--import', stub, cli, '--base-url', 'mock://fixture',
    '--dataset', dataset, '--out', out], { encoding: 'utf8' })
  await writeFile(out, 'previous report')
  for (const [prefix, bytes, suffix] of [
    ['{"query":"synthetic query ', [0xff], '","relevant_ids":[]}'],
    ['{"query":"synthetic query","relevant_ids":["item-', [0xe2, 0x82], '"]}'],
  ]) {
    await writeFile(dataset, Buffer.concat([Buffer.from(prefix), Buffer.from(bytes), Buffer.from(suffix)]))
    const result = run()
    assert.equal(result.status, 1)
    assert.match(result.stderr, /valid UTF-8/)
    assert.equal(result.stdout, '')
    assert.equal(await readFile(out, 'utf8'), 'previous report')
  }
  // A deliberately encoded U+FFFD is valid and must not be confused with decoder recovery.
  await writeFile(dataset, JSON.stringify({ query, relevant_ids: [] }))
  const valid = run()
  assert.equal(valid.status, 0, valid.stderr)
  assert.ok(valid.stdout.includes('fetch: ' + query))
})
