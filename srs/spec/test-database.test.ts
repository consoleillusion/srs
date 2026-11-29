import { describe, expect, test } from 'bun:test'
import { resolve } from 'node:path'

/**
 * The scratch database used by `bun run test:remote` is emptied only when it is
 * marked as scratch. The checks run in their own process
 * (spec/fixtures/scratch-guard.ts), since other test files replace the Turso
 * driver module for the whole run.
 */
describe('scratch database', () => {
  test('a database holding tables it did not create is refused and left as it was; an empty one is marked; a marked one is emptied down to the mark', async () => {
    const child = Bun.spawn(['bun', resolve(import.meta.dir, 'fixtures/scratch-guard.ts')], { env: process.env, stdout: 'pipe', stderr: 'pipe' })
    const [out, err] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
    expect(await child.exited, err).toBe(0)
    const result = JSON.parse(out.trim().split('\n').pop()!) as Record<string, unknown>
    expect(result).toEqual(
      { refused: true
      , keptAfterRefusal: ['customer']
      , markedWhenEmpty: [result.marker]
      , emptiedToMark: [result.marker]
      , marker: '_srs_test_scratch'
      })
  })
})
