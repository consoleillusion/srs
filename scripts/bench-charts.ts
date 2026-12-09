/**
 * The charts of the benchmark chapter, as SVG in a light and a dark version.
 * `scripts/bench-chapter.ts` writes them beside the chapter; the PDF template
 * uses the `-dark` version in the dark build.
 *
 * Colours: the first three slots of the validated categorical palette, one per
 * server, in a fixed order; text in the book's text colours. Every bar carries
 * its value, because two light-mode series colours are below 3:1 against the
 * page, and the chapter also keeps the full table.
 *
 * @module
 */

/** The three servers, in the fixed order that also fixes their colours. */
export const SERVERS = ['TypeScript', 'Hybrid', 'Rust'] as const

type Mode = 'light' | 'dark'

const THEME = {
  light: { series: ['#257de0', '#f47230', '#00b894'], text: '#1c1814', quiet: '#5f5a55', grid: '#cfcac2' },
  dark: { series: ['#338ced', '#e76624', '#00a888'], text: '#ece6d8', quiet: '#a6a6a6', grid: '#3a3733' },
} as const

const FONT = `font-family="Atkinson Hyperlegible Next, Inter, sans-serif"`
const W = 640

/** The rows of the results table, by measure: one number per server. */
export type Results = Map<string, number[]>

/** Read the results table of `bench-results.md`. */
export const parseResults = (markdown: string): Results => {
  const out: Results = new Map()
  for (const line of markdown.split('\n')) {
    const cells = line.split('|').slice(1, -1).map(c => c.trim())
    if (cells.length !== 4 || cells[0] === 'Measure' || cells[0]!.startsWith('-')) continue
    out.set(cells[0]!, cells.slice(1).map(c => Number(c.replace(/,/g, ''))))
  }
  return out
}

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;')
const format = (n: number) => n === 0 ? '0' : n >= 100 ? Math.round(n).toLocaleString('en') : n >= 10 ? n.toFixed(1) : n.toFixed(2)

/** A nice upper bound for an axis that starts at zero. */
const ceiling = (max: number) => {
  const step = 10 ** Math.floor(Math.log10(max))
  for (const m of [1, 2, 2.5, 5, 10]) if (m * step >= max) return m * step
  return 10 * step
}

/** A bar with a 4px rounded end away from the baseline (horizontal or vertical). */
const bar = (x: number, y: number, w: number, h: number, fill: string, horizontal: boolean) => {
  const r = Math.min(4, horizontal ? w : h, horizontal ? h / 2 : w / 2)
  if (r <= 0) return ''
  return horizontal
    ? `<path d="M${x},${y} H${x + w - r} Q${x + w},${y} ${x + w},${y + r} V${y + h - r} Q${x + w},${y + h} ${x + w - r},${y + h} H${x} Z" fill="${fill}"/>`
    : `<path d="M${x},${y + h} V${y + r} Q${x},${y} ${x + r},${y} H${x + w - r} Q${x + w},${y} ${x + w},${y + r} V${y + h} Z" fill="${fill}"/>`
}

const legend = (mode: Mode, y: number) => {
  const t = THEME[mode]
  let x = 0
  return SERVERS.map((name, i) => {
    const s = `<rect x="${x}" y="${y - 9}" width="10" height="10" rx="2" fill="${t.series[i]}"/><text x="${x + 15}" y="${y}" ${FONT} font-size="12" fill="${t.text}">${name}</text>`
    x += 15 + name.length * 7.2 + 22
    return s
  }).join('')
}

const svg = (height: number, title: string, body: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${height}" width="${W}" height="${height}" role="img" aria-label="${escape(title)}">${body}</svg>\n`

/**
 * Grouped vertical bars: one group per category, one bar per server.
 *
 * @param groups - Each category's label and its three values.
 * @param unit - The axis label.
 */
export const groupedBars = (mode: Mode, title: string, unit: string, groups: { label: string; values: number[] }[]) => {
  const t = THEME[mode]
  const top = 50, bottom = 30, left = 52, height = 296
  const plotH = height - top - bottom, plotW = W - left - 8
  const max = ceiling(Math.max(...groups.flatMap(g => g.values)))
  const y = (v: number) => top + plotH - (v / max) * plotH
  let body = legend(mode, 14)
  for (let k = 0; k <= 4; k++) {
    const v = (max / 4) * k
    body += `<line x1="${left}" x2="${W - 8}" y1="${y(v)}" y2="${y(v)}" stroke="${t.grid}" stroke-width="${k === 0 ? 1 : 0.5}"/>`
    body += `<text x="${left - 6}" y="${y(v) + 4}" text-anchor="end" ${FONT} font-size="10" fill="${t.quiet}">${format(v)}</text>`
  }
  body += `<text x="0" y="${top - 16}" ${FONT} font-size="10" fill="${t.quiet}">${escape(unit)}</text>`
  const groupW = plotW / groups.length, barW = Math.min(36, (groupW * 0.7) / 3), gap = 2
  groups.forEach((g, gi) => {
    const x0 = left + gi * groupW + (groupW - (3 * barW + 2 * gap)) / 2
    g.values.forEach((v, i) => {
      const x = x0 + i * (barW + gap)
      body += bar(x, y(v), barW, top + plotH - y(v), t.series[i]!, false)
      body += `<text x="${x + barW / 2}" y="${y(v) - 4}" text-anchor="middle" ${FONT} font-size="9.5" fill="${t.text}">${format(v)}</text>`
    })
    body += `<text x="${left + gi * groupW + groupW / 2}" y="${height - 10}" text-anchor="middle" ${FONT} font-size="12" fill="${t.text}">${escape(g.label)}</text>`
  })
  return svg(height, title, body)
}

/**
 * Typical and slow requests: for each workload and server, a line from p50 (a
 * filled dot) to p99 (a ring). Shorter and further left is better.
 */
export const latencyRanges = (mode: Mode, title: string, rows: { label: string; p50: number[]; p99: number[] }[]) => {
  const t = THEME[mode]
  const top = 44, left = 96, rowH = 16, groupGap = 14
  const height = top + rows.length * (3 * rowH + groupGap) + 22
  const plotW = W - left - 56
  const max = ceiling(Math.max(...rows.flatMap(r => r.p99)))
  const x = (v: number) => left + (v / max) * plotW
  let body = legend(mode, 14)
  body += `<circle cx="${W - 150}" cy="10" r="4" fill="${t.quiet}"/><text x="${W - 142}" y="14" ${FONT} font-size="11" fill="${t.quiet}">p50</text>`
  body += `<circle cx="${W - 100}" cy="10" r="4" fill="none" stroke="${t.quiet}" stroke-width="2"/><text x="${W - 92}" y="14" ${FONT} font-size="11" fill="${t.quiet}">p99</text>`
  const bottomY = height - 22
  for (let k = 0; k <= 4; k++) {
    const v = (max / 4) * k
    body += `<line x1="${x(v)}" x2="${x(v)}" y1="${top - 8}" y2="${bottomY}" stroke="${t.grid}" stroke-width="${k === 0 ? 1 : 0.5}"/>`
    body += `<text x="${x(v)}" y="${bottomY + 14}" text-anchor="middle" ${FONT} font-size="10" fill="${t.quiet}">${format(v)} ms</text>`
  }
  let yy = top
  for (const r of rows) {
    body += `<text x="0" y="${yy + 1.5 * rowH + 4}" ${FONT} font-size="12" fill="${t.text}">${escape(r.label)}</text>`
    for (let i = 0; i < 3; i++) {
      const cy = yy + i * rowH + rowH / 2, c = t.series[i]!
      body += `<line x1="${x(r.p50[i]!)}" x2="${x(r.p99[i]!)}" y1="${cy}" y2="${cy}" stroke="${c}" stroke-width="2"/>`
      body += `<circle cx="${x(r.p50[i]!)}" cy="${cy}" r="4" fill="${c}"/>`
      body += `<circle cx="${x(r.p99[i]!)}" cy="${cy}" r="4" fill="none" stroke="${c}" stroke-width="2"/>`
      body += `<text x="${x(r.p99[i]!) + 8}" y="${cy + 3.5}" ${FONT} font-size="9.5" fill="${t.quiet}">${format(r.p50[i]!)} / ${format(r.p99[i]!)}</text>`
    }
    yy += 3 * rowH + groupGap
  }
  return svg(height, title, body)
}

/** One horizontal bar per server, with its value at the end. */
export const serverBars = (mode: Mode, title: string, unit: string, values: number[]) => {
  const t = THEME[mode]
  const top = 10, left = 96, rowH = 26, height = top + 3 * rowH + 8
  const plotW = W - left - 70
  const max = Math.max(...values)
  let body = ''
  values.forEach((v, i) => {
    const y = top + i * rowH, w = Math.max(2, (v / max) * plotW)
    body += `<text x="0" y="${y + 14}" ${FONT} font-size="12" fill="${t.text}">${SERVERS[i]}</text>`
    body += bar(left, y + 3, w, 16, t.series[i]!, true)
    body += `<text x="${left + w + 6}" y="${y + 15}" ${FONT} font-size="11" fill="${t.text}">${format(v)} ${escape(unit)}</text>`
  })
  body += `<line x1="${left}" x2="${left}" y1="${top}" y2="${top + 3 * rowH}" stroke="${t.grid}" stroke-width="1"/>`
  return svg(height, title, body)
}

/** Every chart of the chapter: its file stem, its title and its SVG for each mode. */
export const charts = (results: Results) => {
  const get = (label: string) => {
    const v = results.get(label)
    if (!v) throw new Error(`bench-results.md has no row "${label}"`)
    return v
  }
  const work = [['List of 20', 'list of 20'], ['One note', 'one note'], ['Create', 'create']] as const
  const noise = [['List', 'Noise list'], ['One note', 'Noise one'], ['Create', 'Noise create']] as const
  const all = (mode: Mode) => ({
    throughput: groupedBars(mode, 'Requests per second', 'requests per second (more is better)',
      work.map(([label, key]) => ({ label, values: get(`${key}: per second`) }))),
    latency: latencyRanges(mode, 'Bearer transport latency',
      work.map(([label, key]) => ({ label, p50: get(`${key}: p50 ms`), p99: get(`${key}: p99 ms`) }))),
    noise: latencyRanges(mode, 'Noise transport latency',
      noise.map(([label, key]) => ({ label, p50: get(`${key}: p50 ms`), p99: get(`${key}: p99 ms`) }))),
    memory: groupedBars(mode, 'Memory', 'MB (less is better)',
      [{ label: 'Idle', values: get('memory idle MB') }, { label: 'After load', values: get('memory after load MB') }]),
    startup: serverBars(mode, 'Startup time', 'ms', get('startup ms')),
  })
  return { light: all('light'), dark: all('dark') }
}
