/**
 * The one way SRS reads a point in time from text, for `date-time` filter
 * values and column defaults: an ISO 8601 date (`2024-01-02`, midnight UTC)
 * or date and time (`2024-01-02T03:04`, with optional seconds, fraction and
 * `Z` or `±hh:mm`; without an offset it is the server's local time). Every
 * part must be in range: no 30 February, no hour 24. The Rust engine reads
 * the same text the same way.
 *
 * @module
 */

const ISO =
  /^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?(Z|[+-]\d{2}:\d{2})?)?$/

const daysIn =
  (year: number, month: number) =>
    month === 2
      ? (year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0) ? 29 : 28)
      : [4, 6, 9, 11].includes(month) ? 30 : 31

/**
 * Milliseconds since the epoch for an ISO 8601 date or date-time.
 *
 * @param text - The text to read.
 * @returns The time, or `NaN` when the text is not an ISO date or date-time with every part in range.
 */
export const parseIsoTime =
  (text: string): number => {
    const match = ISO.exec(text)
    if (!match) return NaN
    const [, y, mo, d, h, mi, s, fraction, offset] = match
    const [year, month, day, hour, minute, second] = [y, mo, d, h ?? '0', mi ?? '0', s ?? '0'].map(Number) as
      [number, number, number, number, number, number]
    const millis = Number((fraction ?? '').padEnd(3, '0').slice(0, 3))
    if (month < 1 || month > 12 || day < 1 || day > daysIn(year, month) || hour > 23 || minute > 59 || second > 59)
      return NaN
    const date = new Date(0)
    if (h === undefined || offset !== undefined) {
      date.setUTCFullYear(year, month - 1, day)
      date.setUTCHours(hour, minute, second, millis)
      if (!offset || offset === 'Z') return date.getTime()
      const [oh, om] = offset.slice(1).split(':').map(Number) as [number, number]
      if (oh > 23 || om > 59) return NaN
      return date.getTime() - (offset[0] === '-' ? -1 : 1) * (oh * 60 + om) * 60_000
    }
    date.setFullYear(year, month - 1, day)
    date.setHours(hour, minute, second, millis)
    return date.getTime()
  }
