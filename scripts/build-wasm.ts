/**
 * Build the protocol crate as WebAssembly (`crates/srs-protocol-wasm`) and
 * write it with its JavaScript bindings to `wasm/`.
 *
 *   bun run build:wasm
 *
 * Needs the Rust target `wasm32-unknown-unknown` and the `wasm-bindgen`
 * command at the same version as the `wasm-bindgen` crate in `Cargo.lock`.
 */
import { join } from 'node:path'

const root = join(import.meta.dir, '..')
const run =
  (command: string[]) => {
    const result = Bun.spawnSync(command, { cwd: root, stdout: 'inherit', stderr: 'inherit' })
    if (result.exitCode !== 0) process.exit(result.exitCode ?? 1)
  }

run(['cargo', 'build', '--release', '--target', 'wasm32-unknown-unknown', '-p', 'srs-protocol-wasm'])
run(
  [ 'wasm-bindgen', '--target', 'web', '--out-dir', 'wasm', '--out-name', 'srs-protocol'
  , join('target', 'wasm32-unknown-unknown', 'release', 'srs_protocol_wasm.wasm')
  ])
console.log('Built wasm/srs-protocol.js and wasm/srs-protocol_bg.wasm')
