/**
 * The replay window of a channel (design book, Transport: replay): the
 * highest counter accepted and which of the {@link REPLAY_WINDOW} below it
 * were seen.
 *
 * @module
 */

/** Size of the replay window in counters. */
export const REPLAY_WINDOW = 1024n

/** Which counters a channel has accepted. */
export type ReplayWindow =
  { /** Whether a counter is new and inside the window. Records nothing. */
    fresh: (n: bigint) => boolean
  /** Record a counter as used. Call only after the message authenticated. */
  , accept: (n: bigint) => void
  }

/** An empty replay window. */
export const createReplayWindow =
  (): ReplayWindow => {
    let highest = -1n
    let seen = 0n
    return (
      { fresh: n => {
          if (n < 0n) return false
          if (n > highest) return true
          const offset = highest - n
          if (offset >= REPLAY_WINDOW) return false
          return ((seen >> offset) & 1n) === 0n
        }
      , accept: n => {
          if (n > highest) {
            const shift = highest < 0n ? REPLAY_WINDOW : n - highest
            seen = shift >= REPLAY_WINDOW ? 1n : ((seen << shift) | 1n) & ((1n << REPLAY_WINDOW) - 1n)
            highest = n
          } else if (highest - n < REPLAY_WINDOW) {
            seen |= 1n << (highest - n)
          }
        }
      })
  }
