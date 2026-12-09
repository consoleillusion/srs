/**
 * A hash of the Rust source of the client's WebAssembly module: the protocol
 * crate and the WebAssembly crate. `bun run build:wasm` writes it beside the
 * committed module, and `spec/protocol-wasm.test.ts` compares it with the
 * source, so a protocol change cannot ship without a new client build.
 *
 * @module
 */
import { createHash } from 'node:crypto'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'

const root = join(import.meta.dir, '..')

/** The files under a folder, recursively, as paths from the repository root. */
const walk = (dir: string): string[] =>
  readdirSync(join(root, dir)).flatMap(name => {
    const path = join(dir, name)
    return statSync(join(root, path)).isDirectory() ? walk(path) : [path]
  })

/**
 * The SHA-256, in hex, of every source file of `crates/srs-protocol` and
 * `crates/srs-protocol-wasm`: their `Cargo.toml` and everything under `src`,
 * by path and content, in path order. Line endings do not count.
 *
 * @returns The hash.
 */
export const protocolSourceHash = (): string => {
  const files = ['crates/srs-protocol', 'crates/srs-protocol-wasm']
    .flatMap(crate => [join(crate, 'Cargo.toml'), ...walk(join(crate, 'src'))])
    .map(path => relative('.', path).split('\\').join('/'))
    .sort()
  const hash = createHash('sha256')
  for (const path of files) {
    hash.update(path + '\0')
    hash.update(readFileSync(join(root, path), 'utf8').replace(/\r\n/g, '\n') + '\0')
  }
  return hash.digest('hex')
}
