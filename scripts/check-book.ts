/**
 * Check the design book against the repository (roadmap v0.7.3, D065). Part
 * of `bun run docs:check`.
 *
 * 1. Every chapter has a `Status:` line saying **Implemented**, **Specified**,
 *    or both.
 * 2. Every repository path the book names in backticks exists: `src/…`,
 *    `spec/…`, `scripts/…`, `conformance/…`, `design/…`, `.github/…`,
 *    `crates/…`, `apps/…`, and the files at the root. A glob must match at
 *    least one file.
 * 3. Every `bun run <script>` names a script in package.json, or in the
 *    package.json of an app under `apps/` that the chapter names.
 * 4. Every `bun src/cli.ts <command>` and `bunx srs <command>` names a command
 *    the CLI has, with flags that command accepts, as its usage text lists
 *    them.
 * 5. Every chapter whose status says **Implemented** names at least one source
 *    file, script or test that exists, in TypeScript or Rust or an app, so the
 *    claim can be checked. Chapters
 *    about the book itself are exempt.
 *
 * @module
 */
import { readdir, stat } from 'node:fs/promises'
import { join, resolve } from 'node:path'

const root = resolve(import.meta.dir, '..')
const designDir = join(root, 'design')

/** Chapters about the book and the process, whose status means "maintained", not "built". */
const ABOUT_THE_BOOK = new Set(['introduction', 'contributing', 'decisions', 'roadmap', 'status', 'goals', 'why', 'stack', 'visual-identity', 'content-style', 'documentation', 'implementation'])

/** Path prefixes that name files in this repository. */
const REPO_PREFIXES = ['src/', 'spec/', 'scripts/', 'conformance/', 'design/', '.github/', 'templates/', 'crates/', 'apps/']
/** Files at the root the book may name. */
const ROOT_FILES = new Set(['package.json', 'CHANGELOG.md', 'README.md', 'AGENTS.md', 'CLAUDE.md', 'Containerfile', 'tsconfig.json', 'typedoc.json', 'bun.lock', '.env.example', '.gitattributes'])

const problems: string[] = []
const problem = (chapter: string, text: string) => problems.push(`design/${chapter}: ${text}`)

const exists = (path: string) => stat(join(root, path)).then(() => true, () => false)

/** Whether a glob such as `src/schema/*.yaml` matches a file. */
const globMatches = async (pattern: string) => {
  for await (const _ of new Bun.Glob(pattern).scan({ cwd: root, dot: true })) return true
  return false
}

const pkg = await Bun.file(join(root, 'package.json')).json() as { scripts: Record<string, string> }
const cli = await Bun.file(join(root, 'src/cli.ts')).text()
const usage = cli.slice(cli.indexOf('const usage = `'), cli.indexOf('`\n', cli.indexOf('const usage = `') + 16))
/** The usage text of each command: its lines from `${srs} <command>` to the next command. */
const commandUsage = new Map<string, string>()
for (const block of usage.split(/\n(?=  \$\{srs\} )/)) {
  const name = block.match(/^\s*\$\{srs\} ([a-z-]+)/)?.[1]
  if (name) commandUsage.set(name, (commandUsage.get(name) ?? '') + block)
}

// Chapters are design/<part>/<chapter>.md; a chapter is reported by that path.
const chapters: string[] = []
for (const part of (await readdir(designDir, { withFileTypes: true })).filter(d => d.isDirectory()).map(d => d.name).sort())
  for (const f of (await readdir(join(designDir, part))).filter(x => x.endsWith('.md')).sort()) chapters.push(`${part}/${f}`)

for (const chapter of chapters) {
  const text = await Bun.file(join(designDir, chapter)).text()

  // 1. A status.
  const status = text.match(/^Status: (.*(?:\n(?!\n).*)*)/m)?.[1] ?? ''
  if (!status) problem(chapter, 'has no "Status:" line')
  else if (!/\*\*(Implemented|Specified)\*\*/.test(status)) problem(chapter, 'its Status line says neither **Implemented** nor **Specified**')

  // 2. Paths.
  const cited: string[] = []
  for (const [, raw] of text.matchAll(/`([^`\n]+)`/g)) {
    const path = raw!.trim().replace(/[),.;:]+$/, '').replace(/:\d+$/, '')
    if (/[<>{}$\s]/.test(path) || path.includes('…')) continue
    // Optional images: the rules say what happens when they are missing.
    if (/^design\/(cover|part)_image\.png$/.test(path)) continue
    const isRepo = REPO_PREFIXES.some(p => path.startsWith(p)) || ROOT_FILES.has(path)
    if (!isRepo) continue
    const found = path.includes('*') ? await globMatches(path) : await exists(path)
    if (!found) problem(chapter, `names \`${path}\`, which does not exist`)
    else if (/^(src|spec|scripts|conformance|crates|apps)\//.test(path)) cited.push(path)
  }

  // 3 and 4. Commands, in code blocks and inline code. An app the chapter
  // names brings its own scripts.
  const scripts = new Set(Object.keys(pkg.scripts))
  for (const app of new Set([...text.matchAll(/`(apps\/[a-z0-9-]+)/g)].map(x => x[1]!))) {
    const file = Bun.file(join(root, app, 'package.json'))
    if (await file.exists()) for (const name of Object.keys((await file.json()).scripts ?? {})) scripts.add(name)
  }
  const code = [...text.matchAll(/```[a-z]*\n([\s\S]*?)```/g)].map(x => x[1]!).join('\n') + '\n'
    + [...text.matchAll(/`([^`\n]+)`/g)].map(x => x[1]!).join('\n')
  for (const line of code.split('\n')) {
    const command = line.replace(/#.*$/, '').trim()
    for (const [, script] of command.matchAll(/\bbun run ([a-z][a-z0-9:-]*)/g))
      if (!scripts.has(script!)) problem(chapter, `runs \`bun run ${script}\`, which is not a script in package.json`)
    const cliCall = command.match(/\b(?:bun src\/cli\.ts|bunx srs)(?: --)? ([a-z][a-z-]*)(.*)$/)
    if (cliCall) {
      const [, name, rest] = cliCall
      const help = commandUsage.get(name!)
      if (!help) { problem(chapter, `runs \`${name}\`, which is not a CLI command`); continue }
      for (const [, flag] of (rest ?? '').matchAll(/(?:^|\s)(--[a-z][a-z-]*)/g))
        if (!help.includes(flag!)) problem(chapter, `runs \`${name} ${flag}\`, a flag the ${name} command does not list`)
    }
  }

  // 5. Implemented claims name something checkable.
  if (/\*\*Implemented\*\*/.test(status) && !ABOUT_THE_BOOK.has(chapter.replace(/^.*\/|\.md$/g, '')) && cited.length === 0)
    problem(chapter, 'says **Implemented** but names no source file, script or test that shows it')
}

if (problems.length > 0) {
  console.error(`The design book does not match the repository (${problems.length}):\n${problems.map(x => `- ${x}`).join('\n')}`)
  process.exit(1)
}
console.log(`The design book matches the repository: ${chapters.length} chapters checked.`)
