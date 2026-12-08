/**
 * The Rust native module (`crates/srs-native`), loaded through Node-API while
 * Rust replaces SRS piece by piece (design book, Implementation plan). Nothing
 * depends on it yet: when the module is not built for this platform,
 * {@link loadNative} returns `undefined` and SRS runs on TypeScript alone.
 *
 * Build it with `bun run build:native`.
 *
 * @module
 */
import { existsSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'

/** A buffer as the native module returns it. */
type Bytes = Uint8Array

/** The Rust registry: queries and access for one built schema, with JSON text both ways. */
export type NativeRegistry =
  { parseListQuery: (resourceType: string, params: string) => string
  , listStatements: (resourceType: string, query: string, scopes: string, hopScopes: string) => string
  , readRowStatement: (resourceType: string, selection: string, id: string, scope: string) => string
  , readRowsStatements: (resourceType: string, selection: string, ids: string, scope: string) => string
  , readScope: (viewer: string, resourceType: string, alias: string) => string
  , writeScope: (viewer: string, resourceType: string) => string
  , deleteScope: (viewer: string, resourceType: string) => string
  , granted: (viewer: string, resourceType: string, operation: string) => boolean
  , quickRead: (viewer: string, resourceType: string, row: string) => number
  }

/** A database opened through Rust: one statement at a time. */
export type NativeStore =
  { query: (sql: string, params: unknown[]) => Promise<{ columns: string[], rows: unknown[][], changes: number, lastInsertRowid: number }>
  , exec: (sql: string) => Promise<void>
  , close: () => Promise<void>
  }

/** What the native module exports; see `crates/srs-native/src/lib.rs`. */
export type NativeModule =
  { version: () => string
  , lengthPrefixed: (fields: Uint8Array[]) => Bytes
  , splitLengthPrefixed: (bytes: Uint8Array, count: number) => Bytes[]
  , decodeCertificate: (bytes: Uint8Array) =>
      { userId: Bytes, loginId: Bytes, sid: Bytes, h: Bytes, sessionPublic: Bytes, issuedAt: number, expiresAt: number }
  , serverKeysFromSecret: (secret: Uint8Array) =>
      { x25519: Bytes, ed25519: Bytes, x25519Private: Bytes, ed25519Private: Bytes, fingerprint: string }
  , srsPrologue: (x25519: Uint8Array, ed25519: Uint8Array) => Bytes
  , transitionMessage:
      (previousX25519: Uint8Array, previousEd25519: Uint8Array, nextX25519: Uint8Array, nextEd25519: Uint8Array
      , stopAt: number) => Bytes
  , checkTransition:
      (previousX25519: Uint8Array, previousEd25519: Uint8Array, nextX25519: Uint8Array, nextEd25519: Uint8Array
      , stopAt: number, signature: Uint8Array) => void
  , x25519PublicKey: (privateKey: Uint8Array) => Bytes
  , NoiseResponder: new (prologue: Uint8Array, staticPrivate: Uint8Array) =>
      { readMessage1: (message: Uint8Array) => Bytes
      , writeMessage2: (payload: Uint8Array) =>
          { message: Bytes, initiatorToResponder: Bytes, responderToInitiator: Bytes, handshakeHash: Bytes }
      }
  , parseEnvelope: (bytes: Uint8Array) => { sid: Bytes, n: bigint, ciphertext: Bytes }
  , seal: (key: Uint8Array, sid: Uint8Array, n: bigint, plaintext: Uint8Array) => Bytes
  , open: (key: Uint8Array, sid: Uint8Array, n: bigint, ciphertext: Uint8Array) => Bytes
  , decodeRequest: (bytes: Uint8Array) =>
      { method: string, path: string, headers: string[][], body: Bytes, signature: Bytes }
  , encodeResponse: (status: number, headers: [string, string][], body: Uint8Array, signature: Uint8Array) => Bytes
  , registrationProofMessage: (h: Uint8Array, userId: Uint8Array, username: string, identityPublic: Uint8Array) => Bytes
  , loginBinder: (sessionKey: Uint8Array, h: Uint8Array, sid: Uint8Array) => Bytes
  , verifyCertificate: (identityPublic: Uint8Array, certificate: Uint8Array, signature: Uint8Array) => boolean
  , requestMessage:
      (h: Uint8Array, sid: Uint8Array, n: bigint, method: string, path: string, contentType: string
      , body: Uint8Array) => Bytes
  , ed25519Verify: (signature: Uint8Array, message: Uint8Array, publicKey: Uint8Array) => boolean
  , ed25519Sign: (message: Uint8Array, seed: Uint8Array) => Bytes
  , signingMessage:
      (method: string, path: string, sessionId: string, timestamp: string, nonce: string, body: Uint8Array) => Bytes
  , ReplayWindow: new () => { fresh: (n: bigint) => boolean, accept: (n: bigint) => void }
  , schemaLoad: (args: string) => string
  , schemaBuild: (loaded: string) => string
  , schemaMigration: (built: string, recorded: string) => string
  , NativeRegistry: new (built: string) => NativeRegistry
  , isoTime: (text: string) => number
  , openEmbeddedStore: (path: string) => Promise<NativeStore>
  , openRemoteStore: (url: string, token: string | null) => NativeStore
  }

/** The file name of the module built for a platform and architecture. */
export const nativeFileName =
  (platform: string = process.platform, arch: string = process.arch): string =>
    `srs-native.${platform}-${arch}.node`

/** Where the module built for this platform is kept. */
export const nativePath =
  (): string => fileURLToPath(new URL(`../../native/${nativeFileName()}`, import.meta.url))

let cached: NativeModule | null | undefined

/**
 * The native module for this platform, or `undefined` when it is not built.
 *
 * @throws When the file exists but cannot be loaded, since that is a broken build, not a missing one.
 */
export const loadNative =
  (): NativeModule | undefined => {
    if (cached !== undefined) return cached ?? undefined
    const path = nativePath()
    cached = existsSync(path) ? createRequire(import.meta.url)(path) as NativeModule : null
    return cached ?? undefined
  }
