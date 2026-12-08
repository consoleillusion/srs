import { describe, expect, test } from 'bun:test'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { bytesToHex, hexToBytes, lengthPrefixed } from '../src/protocol/encoding.ts'
import { loadNative, nativeFileName } from '../src/native/index.ts'

const native = loadNative()
const required = process.env.SRS_NATIVE_REQUIRED === '1'

describe('native module', () => {
  test('is built when CI requires it', () => {
    if (required && !native)
      throw new Error(`native/${nativeFileName()} is missing: run \`bun run build:native\``)
  })

  test.skipIf(!native)('reports the crate version', () => {
    const cargo = readFileSync(join(import.meta.dir, '../crates/srs-native/Cargo.toml'), 'utf8')
    expect(native!.version()).toBe(/^version = "(.+)"$/m.exec(cargo)![1]!)
  })

  const dir = join(import.meta.dir, '../conformance/protocol/encoding')
  const cases =
    readdirSync(dir).filter(name => name.startsWith('length-prefixed-'))
      .map(name => ({ name, ...JSON.parse(readFileSync(join(dir, name), 'utf8')) as { input: { fields: string[] }, output: string } }))

  for (const { name, input, output } of cases)
    test.skipIf(!native)(`lengthPrefixed matches ${name}`, () => {
      expect(bytesToHex(native!.lengthPrefixed(input.fields.map(hexToBytes)))).toBe(output)
    })

  test.skipIf(!native)('lengthPrefixed matches the TypeScript encoder on random fields', () => {
    for (let round = 0; round < 200; round++) {
      const fields =
        Array.from({ length: Math.floor(Math.random() * 6) }
          , () => crypto.getRandomValues(new Uint8Array(Math.floor(Math.random() * 300))))
      expect(bytesToHex(native!.lengthPrefixed(fields))).toBe(bytesToHex(lengthPrefixed(...fields)))
    }
  })
})
