/**
 * Check the design book against the documentation rules in
 * `design/governance/documentation.md`: where chapters live, their
 * frontmatter, the reading order in `design/index.md`, links, headings, and
 * the writing style each chapter declares. Part of `bun run docs:check`.
 *
 * Each finding has a location, a rule, a severity and a message. Findings of
 * severity `error` fail the check; `advice` is printed only.
 *
 * @module
 */
import { readdir } from 'node:fs/promises'
import { join, resolve, dirname, relative } from 'node:path'
import { parse as parseYaml } from 'yaml'

const root = resolve(import.meta.dir, '..')
const designDir = join(root, 'design')

type Severity = 'error' | 'advice'
type Finding = { location: string; rule: string; severity: Severity; message: string }
const findings: Finding[] = []
const report = (location: string, rule: string, message: string, severity: Severity = 'error') =>
  findings.push({ location, rule, severity, message })

/** The style registry: each style's enforcement level. Styles without a validator here are advice only. */
const STYLES: Record<string, Severity> = { ste: 'error', ears: 'error', 'sbvr-se': 'error', gherkin: 'error', ace: 'advice' }

const NAME = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/

/** GitHub's heading slugs, as cmarker labels headings: duplicates get -1, -2. */
export function headingSlugs(markdown: string): Set<string> {
  const seen = new Map<string, number>()
  const out = new Set<string>()
  for (const line of withoutCode(markdown).split('\n')) {
    const m = line.match(/^#{1,6} +(.+?)\s*#*\s*$/)
    if (!m) continue
    let slug = m[1]!.replace(/[`*]/g, '').replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').trim().toLowerCase()
      .replace(/[^\p{L}\p{N}\p{M}\- _]/gu, '').replace(/ /g, '-')
    const n = seen.get(slug) ?? 0
    seen.set(slug, n + 1)
    if (n > 0) slug = `${slug}-${n}`
    out.add(slug)
  }
  return out
}

/** The text with fenced code blocks blanked, keeping line numbers. */
function withoutCode(text: string): string {
  return text.replace(/^(```|~~~)[^\n]*\n[\s\S]*?^\1[ \t]*$/gm, block => block.replace(/[^\n]/g, ''))
}

function splitFrontmatter(text: string): { meta: Record<string, unknown> | null; body: string; offset: number } {
  const m = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n/)
  if (!m) return { meta: null, body: text, offset: 0 }
  let meta: Record<string, unknown> | null = null
  try { meta = parseYaml(m[1]!) ?? {} } catch { meta = null }
  return { meta, body: text.slice(m[0].length), offset: m[0].split('\n').length - 1 }
}

const words = (s: string) => s.split(/\s+/).filter(w => /[\p{L}\p{N}]/u.test(w))

/** Prose with markup reduced to words: inline code is one word, links keep their text. */
function plain(s: string): string {
  return s
    .replace(/`[^`]*`/g, 'CODE')
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/[*_]{1,2}([^*_]+)[*_]{1,2}/g, '$1')
    .replace(/<[^>]+>/g, '')
}

/** Sentences of a run of prose. A full stop inside a number or a version does not end one. */
function sentences(s: string): string[] {
  return plain(s).replace(/\s+/g, ' ').trim()
    .split(/(?<=[.!?])\s+(?=["'(\p{Lu}\p{N}`])/u)
    .map(x => x.trim()).filter(x => words(x).length > 0)
}

type Block = { kind: 'para' | 'item' | 'step' | 'heading'; text: string; line: number; level?: number }

/** The prose blocks of a body: paragraphs, list items and numbered steps; tables and code are left out. */
function blocks(body: string, firstLine: number): Block[] {
  const lines = withoutCode(body).split('\n')
  const out: Block[] = []
  let current: Block | null = null
  const flush = () => { if (current) out.push(current); current = null }
  lines.forEach((line, i) => {
    const n = firstLine + i
    if (/^\s*$/.test(line) || /^\s*\|/.test(line) || /^\s*<!--/.test(line)) { flush(); return }
    const h = line.match(/^(#{1,6}) +(.+)$/)
    if (h) { flush(); out.push({ kind: 'heading', text: h[2]!, line: n, level: h[1]!.length }); return }
    const item = line.match(/^\s*([-*+]|\d+[.)])\s+(.*)$/)
    if (item) { flush(); current = { kind: /\d/.test(item[1]!) ? 'step' : 'item', text: item[2]!, line: n }; return }
    if (current) current.text += ' ' + line.trim()
    else current = { kind: 'para', text: line.trim(), line: n }
  })
  flush()
  return out
}

// ── Style validators ───────────────────────────────────────────────────────
// Each takes Markdown and returns findings for the content its style governs.

const PASSIVE = /\b(?:is|are|was|were|be|been|being)\s+(?:\w+ly\s+)?(?:\w+ed|built|done|given|kept|known|made|read|run|sent|set|shown|taken|written|held|found|chosen|drawn|seen|left|put|meant|paid|told|thrown|split|begun|broken|bound)\b/i

/** ASD-STE100 Simplified Technical English: sentence length, paragraph length, one instruction per step, voice. */
export function validateSte(markdown: string, location: string, firstLine = 1): Finding[] {
  const out: Finding[] = []
  const add = (line: number, rule: string, message: string, severity: Severity = 'error') =>
    out.push({ location: `${location}:${line}`, rule, severity, message })
  for (const b of blocks(markdown, firstLine)) {
    if (b.kind === 'heading') continue
    const list = sentences(b.text)
    const limit = b.kind === 'step' ? 20 : 25
    for (const s of list) {
      const n = words(s).length
      if (n > limit) add(b.line, b.kind === 'step' ? 'ste-procedure-length' : 'ste-sentence-length',
        `${n} words; a ${b.kind === 'step' ? 'procedural' : 'descriptive'} sentence has at most ${limit}: "${s.slice(0, 80)}…"`)
      if (b.kind === 'step' && PASSIVE.test(s)) add(b.line, 'ste-active-voice', `a step uses the passive voice: "${s.slice(0, 80)}"`)
      else if (PASSIVE.test(s)) add(b.line, 'ste-active-voice', `passive voice; use the active voice where you can: "${s.slice(0, 80)}"`, 'advice')
    }
    if (b.kind === 'step' && (list.length > 1 || /;\s|,? and then\b|,\s*then\b/.test(plain(b.text))))
      add(b.line, 'ste-one-instruction', 'a step gives more than one instruction; write one instruction per step')
    if (b.kind === 'para' && list.length > 6) add(b.line, 'ste-paragraph-length', `${list.length} sentences; a paragraph has at most 6`)
  }
  return out
}

const EARS = /^(?:Where [^.]+?, )?(?:While [^.]+?, )?(?:When [^.]+?, |If [^.]+?, then )?(?!(?:Where|While|When|If)\b)(?:[Tt]he |[Aa]n? |Each |Every |No |maid )?[^.,]*? shall (?:not )?\S[^]*?[.]$/

/** EARS requirements: the first paragraph after each requirement heading follows one of the patterns. */
export function validateEars(markdown: string, location: string, firstLine = 1): Finding[] {
  const out: Finding[] = []
  const list = blocks(markdown, firstLine)
  let inRequirements = false
  for (let i = 0; i < list.length; i++) {
    const b = list[i]!
    if (b.kind !== 'heading') continue
    if (b.level! <= 2) { inRequirements = /^requirements\b/i.test(plain(b.text)); continue }
    if (!inRequirements || b.level !== 3) continue
    const next = list[i + 1]
    if (!next || next.kind === 'heading') {
      out.push({ location: `${location}:${b.line}`, rule: 'ears-missing', severity: 'error', message: `requirement "${b.text}" has no text` })
      continue
    }
    for (const s of sentences(next.text)) {
      if (!EARS.test(s))
        out.push({ location: `${location}:${next.line}`, rule: 'ears-pattern', severity: 'error',
          message: `not an EARS requirement (The <system> shall …, When …, While …, If … then …, Where …): "${s.slice(0, 90)}"` })
    }
  }
  return out
}

const VALIDATORS: Record<string, (md: string, location: string, firstLine?: number) => Finding[]> = { ste: validateSte, ears: validateEars }

// ── The book ────────────────────────────────────────────────────────────

const parts = (await readdir(designDir, { withFileTypes: true })).filter(d => d.isDirectory()).map(d => d.name).sort()
for (const f of await readdir(designDir)) {
  if (f.endsWith('.md') && f !== 'index.md') report(`design/${f}`, 'chapter-location', 'a chapter belongs in a part folder: design/<part>/<chapter>.md')
}
type Chapter = { part: string; name: string; path: string; text: string; meta: Record<string, unknown> | null; body: string; offset: number; slugs: Set<string> }
const chapters: Chapter[] = []
for (const part of parts) {
  for (const f of (await readdir(join(designDir, part))).filter(x => x.endsWith('.md')).sort()) {
    const name = f.replace(/\.md$/, '')
    const path = `${part}/${f}`
    const text = await Bun.file(join(designDir, path)).text()
    const { meta, body, offset } = splitFrontmatter(text)
    chapters.push({ part, name, path, text, meta, body, offset, slugs: headingSlugs(body) })
    if (!NAME.test(part)) report(`design/${path}`, 'chapter-location', `part name "${part}" is not lowercase words joined by hyphens`)
    if (!NAME.test(name)) report(`design/${path}`, 'chapter-location', `chapter name "${name}" is not lowercase words joined by hyphens`)
  }
}
const byName = new Map<string, Chapter[]>()
for (const c of chapters) byName.set(c.name, [...(byName.get(c.name) ?? []), c])
for (const [name, list] of byName) if (list.length > 1)
  report(`design/${list[1]!.path}`, 'chapter-identity', `chapter name "${name}" is also used by design/${list[0]!.path}; addresses <chapter>#<heading> must be unique`)

for (const c of chapters) {
  const at = `design/${c.path}`
  // Frontmatter.
  if (!c.meta) { report(at, 'frontmatter', 'the chapter does not start with YAML frontmatter'); continue }
  for (const field of ['style', 'summary', 'links']) if (!(field in c.meta)) report(at, 'frontmatter', `the frontmatter has no "${field}" field`)
  const style = String(c.meta.style ?? '')
  if (!(style in STYLES)) report(at, 'declared-style', `style "${style}" is not a registered style (${Object.keys(STYLES).join(', ')})`)
  const summary = String(c.meta.summary ?? '')
  if (words(summary).length > 60) report(at, 'summary-length', `the summary has ${words(summary).length} words; at most 60`)
  if (!Array.isArray(c.meta.links)) report(at, 'frontmatter', 'links is not a list')
  for (const link of (Array.isArray(c.meta.links) ? c.meta.links : []) as string[]) {
    const [name, anchor] = String(link).split('#')
    const target = byName.get(name!)?.[0]
    if (!target) report(at, 'links', `link "${link}" names no chapter`)
    else if (anchor && !target.slugs.has(anchor)) report(at, 'links', `link "${link}": ${target.path} has no heading "${anchor}"`)
  }
  // Headings.
  const titles = [...withoutCode(c.body).matchAll(/^# +(.+)$/gm)]
  if (titles.length !== 1) report(at, 'chapter-identity', `the chapter has ${titles.length} level-1 headings; it has exactly one, its title`)
  withoutCode(c.body).split('\n').forEach((line, i) => {
    if (/^#{1,6} +\d/.test(line)) report(`${at}:${c.offset + i + 1}`, 'unnumbered-headings', `a heading starts with a number: "${line}"`)
  })
  // Links in the text.
  for (const [, href] of withoutCode(c.body).matchAll(/\]\(([^)\s]+)\)/g)) {
    if (/^[a-z]+:/.test(href!) || href!.startsWith('mailto:')) continue
    if (href!.startsWith('#')) { report(at, 'links', `link "${href}": write it as <file>.md${href}, so it works from any chapter`); continue }
    const [file, anchor] = href!.split('#')
    if (!file!.endsWith('.md')) continue
    const targetPath = relative(designDir, resolve(dirname(join(designDir, c.path)), file!))
    const target = chapters.find(x => x.path === targetPath)
    if (!target) report(at, 'links', `link "${href}" names no chapter`)
    else if (anchor && !target.slugs.has(anchor)) report(at, 'links', `link "${href}": ${target.path} has no heading "${anchor}"`)
  }
  // Writing style, for the body and for fenced blocks in another registered style.
  const validator = VALIDATORS[style]
  const severity = STYLES[style] ?? 'advice'
  const record = (f: Finding) => findings.push(severity === 'error' ? f : { ...f, severity: 'advice' })
  if (validator) validator(c.body, at, c.offset + 1).forEach(record)
  else if (style in STYLES) report(at, 'validator', `no validator is configured for style "${style}"`, 'advice')
  for (const m of c.body.matchAll(/^```([a-z-]+)\n([\s\S]*?)^```/gm)) {
    const embedded = VALIDATORS[m[1]!]
    if (embedded) embedded(m[2]!, at, c.offset + c.body.slice(0, m.index).split('\n').length + 1).forEach(f => findings.push(STYLES[m[1]!] === 'error' ? f : { ...f, severity: 'advice' }))
  }
}

// The reading order.
const indexText = await Bun.file(join(designDir, 'index.md')).text().catch(() => '')
if (!indexText) report('design/index.md', 'reading-order', 'design/index.md does not exist')
else {
  const lines = indexText.split('\n').filter(l => l.trim())
  if (!/^# \S/.test(lines[0] ?? '')) report('design/index.md', 'reading-order', 'the first line is not the design title as a level-1 heading')
  const listed: string[] = []
  for (const l of lines.slice(1)) {
    const m = l.match(/^- (\S+\.md)$/)
    if (!m) { report('design/index.md', 'reading-order', `"${l}" is not a bulleted file path`); continue }
    listed.push(m[1]!)
    if (!chapters.some(c => c.path === m[1])) report('design/index.md', 'complete-index', `${m[1]} does not exist`)
  }
  for (const c of chapters) if (!listed.includes(c.path)) report(`design/${c.path}`, 'complete-index', 'design/index.md does not list this chapter')
  const order = listed.map(p => p.split('/')[0])
  order.forEach((p, i) => { if (i > 0 && p !== order[i - 1] && order.slice(0, i - 1).includes(p)) report('design/index.md', 'reading-order', `part "${p}" appears in two places`) })
}

const errors = findings.filter(f => f.severity === 'error')
const advice = findings.filter(f => f.severity === 'advice')
const show = (f: Finding) => `- ${f.location} [${f.rule}] ${f.message}`
if (process.argv.includes('--advice') && advice.length) console.log(`Advice (${advice.length}):\n${advice.map(show).join('\n')}`)
if (errors.length) {
  console.error(`The design book breaks the documentation rules (${errors.length}):\n${errors.map(show).join('\n')}`)
  process.exit(1)
}
console.log(`The design book follows the documentation rules: ${chapters.length} chapters, ${advice.length} advice.`)
