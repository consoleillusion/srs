/**
 * Build the Rust server (`crates/srs-server`) in release mode and copy the
 * `srs` program to `native/`, named for this platform and architecture. The
 * console page's script is bundled first, into `native/console-app.js`, so
 * the program carries it.
 * On Linux on x86-64 it is a static binary (musl), which runs on any Linux
 * with no other files.
 *
 *   bun run build:server
 *
 * Needs a Rust toolchain (`cargo`); on Linux, also the musl target
 * (`rustup target add x86_64-unknown-linux-musl`) and musl's C compiler,
 * `musl-gcc` (the `musl-tools` package).
 */
import { copyFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'

const root = join(import.meta.dir, '..')
mkdirSync(join(root, 'native'), { recursive: true })
const { buildConsole } = await import('../src/console/serve.ts')
await Bun.write(join(root, 'native', 'console-app.js'), await buildConsole())
const linux = process.platform === 'linux' && process.arch === 'x64'
const target = linux ? ['--target', 'x86_64-unknown-linux-musl'] : []
const build =
  Bun.spawnSync(
    ['cargo', 'build', '--release', '-p', 'srs-server', ...target]
    , { cwd: root
      , stdout: 'inherit'
      , stderr: 'inherit'
      , env: { ...process.env, ...(linux ? { CC_x86_64_unknown_linux_musl: process.env.CC_x86_64_unknown_linux_musl ?? 'musl-gcc' } : {}) }
      })
if (build.exitCode !== 0) process.exit(build.exitCode ?? 1)

const program = process.platform === 'win32' ? 'srs.exe' : 'srs'
const built = join(root, 'target', ...(linux ? ['x86_64-unknown-linux-musl'] : []), 'release', program)
const name = `srs.${process.platform}-${process.arch}${process.platform === 'win32' ? '.exe' : ''}`
mkdirSync(join(root, 'native'), { recursive: true })
copyFileSync(built, join(root, 'native', name))
console.log(`Built native/${name}`)
