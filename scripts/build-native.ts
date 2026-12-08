/**
 * Build the Rust native module (`crates/srs-native`) in release mode and copy
 * it to `native/`, named for this platform and architecture, where
 * `src/native/index.ts` loads it.
 *
 *   bun run build:native
 *
 * Needs a Rust toolchain (`cargo`).
 */
import { copyFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { nativeFileName, nativePath } from '../src/native/index.ts'

const root = join(import.meta.dir, '..')
const build = Bun.spawnSync(['cargo', 'build', '--release', '-p', 'srs-native'], { cwd: root, stdout: 'inherit', stderr: 'inherit' })
if (build.exitCode !== 0) process.exit(build.exitCode ?? 1)

const library =
  { darwin: 'libsrs_native.dylib', win32: 'srs_native.dll' }[process.platform as string] ?? 'libsrs_native.so'
mkdirSync(join(root, 'native'), { recursive: true })
copyFileSync(join(root, 'target', 'release', library), nativePath())
console.log(`Built native/${nativeFileName()}`)
