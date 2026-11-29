/**
 * Check the package as it would be published, the way a new user meets it
 * (design book, Deployment reference, *From npm*; roadmap v0.7.3).
 *
 * In a new empty folder it runs the documented steps: `bun init -y`,
 * `bun add` of the packed archive, a schema, `bunx srs init schemas`, the
 * printed settings into `.env`, and `bunx srs serve`. Then, through the
 * installed `@consoleillusion/srs/client`, over the default Noise transport
 * pinned to the printed fingerprint, it registers, creates a row and reads it
 * back, and it loads `@consoleillusion/srs/serverless`.
 *
 * ```sh
 * bun run check:package
 * ```
 *
 * @module
 */
import { mkdtemp, readdir, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const root = resolve(import.meta.dir, '..')
const work = await mkdtemp(join(tmpdir(), 'srs-package-check-'))
const site = join(work, 'site')
let server: ReturnType<typeof Bun.spawn> | undefined

/** Run a command in `cwd`, stopping with its output when it fails. */
const run =
  async (command: string[], cwd: string, env: Record<string, string | undefined> = process.env) => {
    const child = Bun.spawn(command, { cwd, env, stdout: 'pipe', stderr: 'pipe', stdin: 'ignore' })
    const [out, err] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
    if (await child.exited !== 0) throw new Error(`\`${command.join(' ')}\` failed in ${cwd}:\n${out}${err}`)
    return out + err
  }

const step = (text: string) => console.log(`- ${text}`)

try {
  step('packing the package as npm publish would')
  await run(['bun', 'pm', 'pack', '--destination', work, '--quiet'], root)
  const archive = (await readdir(work)).find(x => x.endsWith('.tgz'))
  if (!archive) throw new Error('bun pm pack wrote no archive')

  step('installing it in a new empty folder')
  await Bun.write(join(site, '.keep'), '')
  await run(['bun', 'init', '-y'], site)
  await run(['bun', 'add', join(work, archive)], site)

  step('bunx srs init schemas')
  await Bun.write(join(site, 'schemas', 'note.yaml'), [
    '$schema: https://json-schema.org/draft/2020-12/schema',
    'title: Note',
    'type: object',
    'additionalProperties: false',
    'description: A note, private to its owner.',
    'properties:',
    '  body:',
    '    type: string',
    '    minLength: 1',
    'required: [body]',
    '',
  ].join('\n'))
  const init = await run(['bunx', 'srs', 'init', 'schemas'], site)
  const setting = (name: string) => init.match(new RegExp(`^\\s*(${name}=\\S+)`, "m"))?.[1]
  const settings = ['OPAQUE_SERVER_SETUP', 'SRS_SERVER_KEYS'].map(setting)
  if (settings.some(x => !x)) throw new Error(`init printed no OPAQUE_SERVER_SETUP or SRS_SERVER_KEYS:\n${init}`)
  if (!init.includes('bunx srs')) throw new Error(`init's next steps should say \`bunx srs\` in a project that depends on SRS:\n${init}`)
  const fingerprint = init.match(/srs1:[a-z2-7]+/)?.[0]
  if (!fingerprint) throw new Error(`init printed no server fingerprint:\n${init}`)
  await Bun.write(join(site, '.env'), `${settings.join('\n')}\n`)

  step('bunx srs serve')
  const port = 20000 + Math.floor(Math.random() * 20000)
  server = Bun.spawn(['bunx', 'srs', 'serve', '--port', String(port)], { cwd: site, env: process.env, stdout: 'pipe', stderr: 'pipe' })
  let ready = false
  for (let i = 0; i < 150 && !ready; i++) {
    ready = await fetch(`http://127.0.0.1:${port}/readyz`).then(r => r.ok, () => false)
    if (!ready) {
      if (server.exitCode !== null) throw new Error(`bunx srs serve stopped:\n${await new Response(server.stderr as ReadableStream).text()}`)
      await Bun.sleep(100)
    }
  }
  if (!ready) throw new Error('bunx srs serve did not answer /readyz in 15 seconds')

  step('register, write and read through @consoleillusion/srs/client; load @consoleillusion/srs/serverless')
  await Bun.write(join(site, 'use.ts'), `
    import { createSecureClient } from '@consoleillusion/srs/client'
    import { createHandler } from '@consoleillusion/srs/serverless'
    if (typeof createHandler !== 'function') throw new Error('@consoleillusion/srs/serverless has no createHandler')
    const client = createSecureClient({ baseUrl: 'http://127.0.0.1:${port}', serverKey: '${fingerprint}' })
    await client.register({ username: 'checker', password: 'a long password for the check' })
    if (!client.isSignedIn) await client.login({ username: 'checker', password: 'a long password for the check' })
    const headers = { accept: 'application/vnd.api+json', 'content-type': 'application/vnd.api+json' }
    const created = (await client.request('/note', { method: 'POST', headers, body: JSON.stringify({ data: { type: 'note', attributes: { body: 'hello' } } }) })).json()
    const read = (await client.request('/note/' + created.data.id, { headers })).json()
    if (read.data.attributes.body !== 'hello') throw new Error('read back ' + JSON.stringify(read))
    console.log('ok')
  `)
  const used = await run(['bun', 'use.ts'], site)
  if (!used.trim().endsWith('ok')) throw new Error(`the client check did not finish:\n${used}`)

  console.log('\nThe package installs and works from an empty folder.')
} finally {
  server?.kill()
  await server?.exited
  await rm(work, { recursive: true, force: true })
}
