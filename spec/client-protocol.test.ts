import { describe, expect, test } from 'bun:test'
import { randomBytes } from '../src/client/crypto.ts'
import { clientProtocol, loadWasmProtocol, tsClientProtocol, type ClientProtocol } from '../src/client/protocol.ts'
import { sourceHash } from '../src/client/wasm/srs-protocol-client-bytes.ts'
import { ProtocolError } from '../src/protocol/errors.ts'
import { keyPairFromPrivate, responder } from '../src/protocol/noise.ts'
import { serverKeysFromSecret, srsPrologue, transitionMessage } from '../src/protocol/server-keys.ts'
import { ed25519Sign } from '../src/client/crypto.ts'
import { protocolSourceHash } from '../scripts/protocol-source-hash.ts'

const ts = tsClientProtocol
const wasm = await loadWasmProtocol()

/** The error code a call fails with, or 'ok'. */
const outcome =
  (run: () => unknown): string => {
    try {
      run()
      return 'ok'
    } catch (error) {
      return error instanceof ProtocolError ? error.code : `not a ProtocolError: ${error}`
    }
  }

/**
 * Both implementations give the same result, or fail with the same code. Where
 * TypeScript fails with a library error instead of a `ProtocolError` (a key of
 * the wrong length), WebAssembly must fail too, with a `ProtocolError`.
 */
const same =
  (run: (p: ClientProtocol) => unknown) => {
    const a = outcome(() => run(ts)), b = outcome(() => run(wasm))
    if (a.startsWith('not a ProtocolError')) expect(b).not.toBe('ok')
    else expect(b).toBe(a)
    if (a === 'ok') expect(run(wasm)).toEqual(run(ts))
  }

const sizes = [0, 1, 15, 16, 17, 31, 32, 33, 64]
const bytesOf = (n: number) => randomBytes(n)

describe('client protocol', () => {
  test('the committed WebAssembly build matches the Rust source', () => {
    if (sourceHash !== protocolSourceHash())
      throw new Error('src/client/wasm/ is older than crates/srs-protocol or crates/srs-protocol-wasm: run `bun run build:wasm`')
  })

  test('wasm is the default', async () => {
    expect((await clientProtocol()).implementation).toBe('wasm')
    expect((await clientProtocol('ts')).implementation).toBe('ts')
  })

  test('server keys, fingerprints and transitions agree', () => {
    for (let i = 0; i < 20; i++) {
      const previous = serverKeysFromSecret(bytesOf(64)), next = serverKeysFromSecret(bytesOf(64))
      same(p => p.srsPrologue(previous))
      same(p => p.fingerprint(previous))
      same(p => p.checkFingerprint(previous, previous.fingerprint))
      same(p => p.checkFingerprint(previous, ` ${previous.fingerprint.toUpperCase()} `))
      same(p => p.checkFingerprint(previous, next.fingerprint))
      const stopAt = Date.now() + 86_400_000
      const signature = ed25519Sign(transitionMessage(previous, next, stopAt), previous.ed25519Private)
      same(p => p.checkTransition(previous, next, stopAt, signature))
      same(p => p.checkTransition(previous, next, stopAt + 1, signature))
      same(p => p.checkTransition(previous, next, 1.5, signature))
    }
    for (const n of sizes) {
      const keys = { x25519: bytesOf(n), ed25519: bytesOf(32) }
      same(p => p.fingerprint(keys))
    }
  })

  test('each handshake completes with a TypeScript server, with the same keys on both sides', () => {
    for (const p of [ts, wasm]) {
      const server = serverKeysFromSecret(bytesOf(64))
      const prologue = srsPrologue(server)
      const client = p.initiator({ prologue: p.srsPrologue(server), responderStatic: server.x25519 })
      const side = responder({ prologue, staticKey: keyPairFromPrivate(server.x25519Private) })
      expect(side.readMessage1(client.writeMessage1(new Uint8Array(0)))).toEqual(new Uint8Array(0))
      const sid = bytesOf(16)
      const { message, result } = side.writeMessage2(sid)
      const read = client.readMessage2(message)
      expect(read.payload).toEqual(sid)
      expect(read.result).toEqual(result)
    }
    const prologue = bytesOf(8), short = bytesOf(31)
    same(p => p.initiator({ prologue, responderStatic: short }))
  })

  test('envelopes and requests agree', () => {
    for (let i = 0; i < 50; i++) {
      const key = bytesOf(32), sid = bytesOf(16), n = BigInt(i * 977)
      const plaintext =
        ts.encodeRequest(
          { method: ['get', 'POST', 'Patch'][i % 3]!, path: `/note/${i}?page[size]=${i}`
          , headers: [['content-type', 'application/vnd.api+json'], ['x-request-id', `r${i}`]]
          , body: bytesOf(i), signature: i % 2 ? bytesOf(64) : new Uint8Array(0) })
      same(p => p.encodeRequest(
        { method: ['get', 'POST', 'Patch'][i % 3]!, path: `/note/${i}?page[size]=${i}`
        , headers: [['content-type', 'application/vnd.api+json'], ['x-request-id', `r${i}`]]
        , body: plaintext.subarray(0, i), signature: new Uint8Array(0) }))
      const sealed = ts.seal(key, sid, n, plaintext)
      same(p => p.seal(key, sid, n, plaintext))
      same(p => p.parseEnvelope(sealed))
      const parsed = ts.parseEnvelope(sealed)
      same(p => p.open(key, sid, n, parsed.ciphertext))
      const tampered = parsed.ciphertext.slice()
      tampered[i % tampered.length]! ^= 1
      same(p => p.open(key, sid, n, tampered))
      same(p => p.open(key, sid, n + 1n, parsed.ciphertext))
      same(p => p.parseEnvelope(sealed.subarray(0, i)))
      const body = bytesOf(i % 3)
      const response = new Uint8Array([...[0, 0, 0, 3], ...new TextEncoder().encode('201'), 0, 0, 0, 0, 0, 0, 0, i % 3, ...body, 0, 0, 0, 0])
      same(p => p.decodeResponse(response))
    }
    for (const n of sizes) {
      const key = bytesOf(n), sid = bytesOf(16), plain = bytesOf(4), junk = bytesOf(n)
      same(p => p.seal(key, sid, 0n, plain))
      same(p => p.decodeResponse(junk))
    }
  })

  test('account messages, identity wrapping and certificates agree', () => {
    for (let i = 0; i < 30; i++) {
      const h = bytesOf(32), sid = bytesOf(16), userId = bytesOf(16), identityPrivate = bytesOf(32)
      const identityPublic = ts.ed25519PublicKey(identityPrivate)
      same(p => p.ed25519PublicKey(identityPrivate))
      same(p => p.ed25519Sign(h, identityPrivate))
      same(p => p.registrationProofMessage(h, userId, `user${i}`, identityPublic))
      const sessionKey = bytesOf(64)
      same(p => p.loginBinder(sessionKey, h, sid))
      const exportKey = bytesOf(64), nonce = bytesOf(24)
      same(p => p.wrapIdentity({ exportKey, userId, identityPublic, identityPrivate, nonce }))
      const wrapped = ts.wrapIdentity({ exportKey, userId, identityPublic, identityPrivate, nonce })
      same(p => p.unwrapIdentity({ exportKey, userId, identityPublic, wrapped }))
      const otherKey = bytesOf(64), otherPublic = bytesOf(32)
      same(p => p.unwrapIdentity({ exportKey: otherKey, userId, identityPublic, wrapped }))
      same(p => p.unwrapIdentity({ exportKey, userId, identityPublic: otherPublic, wrapped }))
      const now = Date.now()
      const cert =
        { userId, loginId: bytesOf(16), sid, h, sessionPublic: bytesOf(32), issuedAt: now, expiresAt: now + 1000 * (i + 1) }
      const body = bytesOf(i)
      same(p => p.signCertificate(identityPrivate, cert))
      same(p => p.signCertificate(identityPrivate, { ...cert, expiresAt: now }))
      same(p => p.requestMessage(
        { h, sid, n: BigInt(i), method: 'post', path: `/a/${i}`, contentType: i % 2 ? '' : 'application/json', body }))
    }
    for (const n of sizes) {
      const a = bytesOf(32), b = bytesOf(n), c = bytesOf(16), d = bytesOf(32), e = bytesOf(64), f = bytesOf(32)
      same(p => p.loginBinder(a, b, c))
      same(p => p.registrationProofMessage(a, b, 'a', d))
      same(p => p.ed25519PublicKey(b))
      same(p => p.wrapIdentity({ exportKey: e, userId: c, identityPublic: d, identityPrivate: f, nonce: b }))
    }
  })
})
