import { describe, expect, test } from 'bun:test'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'

const dir = join(import.meta.dir, '../wasm')
const built = existsSync(join(dir, 'srs-protocol.js'))
const required = process.env.SRS_WASM_REQUIRED === '1'

type Wasm = { initSync: (options: { module: Uint8Array }) => unknown, runCase: (text: string) => string, version: () => string }

const load =
  async (): Promise<Wasm> => {
    const wasm = await import(join(dir, 'srs-protocol.js')) as Wasm
    wasm.initSync({ module: readFileSync(join(dir, 'srs-protocol_bg.wasm')) })
    return wasm
  }

const caseFiles =
  (folder: string): string[] =>
    readdirSync(folder).sort().flatMap(name => {
      const path = join(folder, name)
      return statSync(path).isDirectory() ? caseFiles(path) : name.endsWith('.json') ? [path] : []
    })

describe('protocol as WebAssembly', () => {
  test('is built when CI requires it', () => {
    if (required && !built) throw new Error('wasm/srs-protocol.js is missing: run `bun run build:wasm`')
  })

  test.skipIf(!built)('passes every protocol conformance case', async () => {
    const wasm = await load()
    const cargo = readFileSync(join(import.meta.dir, '../crates/srs-protocol-wasm/Cargo.toml'), 'utf8')
    expect(wasm.version()).toBe(/^version = "(.+)"$/m.exec(cargo)![1]!)
    const root = join(import.meta.dir, '../conformance/protocol')
    const files = caseFiles(root)
    const failures =
      files.map(file => [relative(root, file), wasm.runCase(readFileSync(file, 'utf8'))] as const)
        .filter(([, why]) => why !== '')
        .map(([name, why]) => `${name}: ${why}`)
    expect(failures).toEqual([])
    expect(files.length).toBeGreaterThanOrEqual(72)
  })
})
