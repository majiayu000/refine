import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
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
