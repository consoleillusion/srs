import { describe, expect, test } from 'bun:test'
import { bytesToHex, lengthPrefixed } from '../src/protocol/encoding.ts'
import { initiator } from '../src/protocol/noise.ts'
import { loadNative } from '../src/native/index.ts'
import { chooseProtocol, protocol, rustProtocol, tsProtocol, type ServerProtocol } from '../src/native/protocol.ts'

const native = loadNative()
const rust = native ? rustProtocol(native) : undefined
const random = (length: number) => crypto.getRandomValues(new Uint8Array(length))
const randomLength = (max: number) => random(Math.floor(Math.random() * (max + 1)))

/** What a call gave: its value as comparable text, or its error code. */
const outcome =
  (run: () => unknown): string => {
    try {
      return `ok ${show(run())}`
    } catch (error) {
      return `error ${(error as { code?: string }).code ?? (error as Error).message}`
    }
  }

const show =
  (value: unknown): string =>
    value instanceof Uint8Array ? bytesToHex(value)
    : typeof value === 'bigint' ? `${value}n`
    : Array.isArray(value) ? `[${value.map(show).join(',')}]`
    : value !== null && typeof value === 'object'
      ? `{${Object.entries(value).map(([k, v]) => `${k}:${show(v)}`).join(',')}}`
      : JSON.stringify(value) ?? 'undefined'

/** Expect TypeScript and Rust to give the same outcome. */
const same =
  (run: (impl: ServerProtocol) => unknown) =>
    expect(outcome(() => run(rust!))).toBe(outcome(() => run(tsProtocol)))

describe('protocol setting', () => {
  test('the process uses the implementation SRS_IMPL_PROTOCOL names', () => {
    expect(protocol.implementation).toBe(process.env.SRS_IMPL_PROTOCOL === 'rust' ? 'rust' : 'ts')
  })

  test('refuses anything but ts or rust', () => {
    expect(chooseProtocol('').implementation).toBe('ts')
    expect(() => chooseProtocol('go')).toThrow('SRS_IMPL_PROTOCOL must be ts or rust')
  })
})

describe.skipIf(!rust)('Rust and TypeScript protocols agree', () => {
  test('on length-prefixed fields, including malformed ones', () => {
    for (let round = 0; round < 300; round++) {
      const fields = Array.from({ length: Math.floor(Math.random() * 5) }, () => randomLength(40))
      const joined = lengthPrefixed(...fields)
      const cut = joined.subarray(0, Math.floor(Math.random() * (joined.length + 1)))
      for (const count of [fields.length, fields.length + 1])
        for (const bytes of [joined, cut, randomLength(30)])
          same(impl => impl.splitLengthPrefixed(bytes, count))
    }
  })

  test('on decoding requests, certificates and envelopes from random bytes', () => {
    const shapes =
      [ () => randomLength(80)
      , () => lengthPrefixed('GET', '/rows', lengthPrefixed('accept', 'x'), randomLength(10), new Uint8Array(0))
      , () => lengthPrefixed(randomLength(3), '/x', randomLength(9), new Uint8Array(0), randomLength(64))
      , () => lengthPrefixed('POST', 'nope', new Uint8Array(0), new Uint8Array(0), new Uint8Array(0))
      ]
    for (let round = 0; round < 300; round++) {
      const bytes = shapes[round % shapes.length]!()
      same(impl => impl.decodeRequest(bytes))
      same(impl => impl.decodeCertificate(bytes))
      same(impl => impl.parseEnvelope(bytes))
    }
  })

  test('on server keys, transitions and signatures', () => {
    for (let round = 0; round < 40; round++) {
      const secret = random(64)
      same(impl => impl.serverKeysFromSecret(secret))
      const previous = tsProtocol.serverKeysFromSecret(secret)
      const next = tsProtocol.serverKeysFromSecret(random(64))
      const stopAt = Math.floor(Math.random() * 2 ** 40)
      same(impl => impl.transitionMessage(previous, next, stopAt))
      same(impl => impl.srsPrologue(previous))
      const signature = tsProtocol.ed25519Sign(tsProtocol.transitionMessage(previous, next, stopAt), previous.ed25519Private)
      same(impl => impl.ed25519Sign(tsProtocol.transitionMessage(previous, next, stopAt), previous.ed25519Private))
      const tampered = signature.slice()
      tampered[round % 64]! ^= 1
      for (const sig of [signature, tampered, signature.subarray(0, 63)]) {
        same(impl => impl.checkTransition(previous, next, stopAt, sig))
        same(impl => impl.ed25519Verify(sig, tsProtocol.transitionMessage(previous, next, stopAt), previous.ed25519))
      }
      same(impl => impl.checkTransition(previous, next, 2 ** 60, signature))
    }
  })

  test('on account messages and bearer signing', () => {
    for (let round = 0; round < 40; round++) {
      const h = random(32), sid = random(16), userId = random(16), key = random(32)
      const sessionKey = randomLength(64), body = randomLength(100), bearerBody = randomLength(20), cert = randomLength(160), sig = random(64)
      same(impl => impl.registrationProofMessage(h, userId, `user${round}`, key))
      same(impl => impl.registrationProofMessage(h, userId.subarray(0, 15), 'x', key))
      same(impl => impl.loginBinder(sessionKey, h, sid))
      same(impl => impl.loginBinder(key, h.subarray(1), sid))
      same(impl => impl.requestMessage(
        { h, sid, n: BigInt(round) * 2n ** 40n, method: 'patch', path: '/rows/1?x=ü', contentType: 'application/json'
        , body }))
      same(impl => impl.signingMessage(
        { method: 'post', path: '/x', sessionId: 'ABC', timestamp: '1', nonce: 'n', body: bearerBody }))
      same(impl => impl.verifyCertificate(key, cert, sig))
    }
  })

  test('on replay windows', () => {
    for (let round = 0; round < 20; round++) {
      const ts = tsProtocol.createReplayWindow(), rs = rust!.createReplayWindow()
      let base = 0n
      for (let step = 0; step < 400; step++) {
        base += BigInt(Math.floor(Math.random() * (step % 50 === 0 ? 3000 : 4)))
        const n = base - BigInt(Math.floor(Math.random() * 1100))
        expect(rs.fresh(n)).toBe(ts.fresh(n))
        if (ts.fresh(n)) {
          ts.accept(n)
          rs.accept(n)
        }
      }
    }
  })

  test('a TypeScript client completes a handshake and exchanges envelopes with the Rust server side', () => {
    const keys = tsProtocol.serverKeysFromSecret(random(64))
    const prologue = rust!.srsPrologue(keys)
    const client = initiator({ prologue, responderStatic: keys.x25519 })
    const server = rust!.responder({ prologue, staticKey: rust!.keyPairFromPrivate(keys.x25519Private) })
    expect(server.readMessage1(client.writeMessage1(new Uint8Array(0)))).toEqual(new Uint8Array(0))
    const sid = random(16)
    const { message, result } = server.writeMessage2(sid)
    const { payload, result: clientResult } = client.readMessage2(message)
    expect(payload).toEqual(sid)
    expect(result).toEqual(clientResult)

    const request = lengthPrefixed('GET', '/rows', new Uint8Array(0), new Uint8Array(0), new Uint8Array(0))
    const sealed = tsProtocol.seal(clientResult.initiatorToResponder, sid, 7n, request)
    const parsed = rust!.parseEnvelope(sealed)
    expect(parsed.n).toBe(7n)
    expect(rust!.decodeRequest(rust!.open(result.initiatorToResponder, sid, parsed.n, parsed.ciphertext)).path).toBe('/rows')
    same(impl => impl.open(result.initiatorToResponder, sid, 8n, parsed.ciphertext))
    same(impl => impl.seal(result.responderToInitiator, sid, 2n ** 64n - 2n, request))
    same(impl => impl.seal(result.responderToInitiator, sid, 2n ** 64n - 1n, request))
    const responseBody = random(9)
    same(impl => impl.encodeResponse({ status: 201, headers: [['Content-Type', 'x'], ['location', '/rows/1']], body: responseBody, signature: new Uint8Array(0) }))
  })

  test('refuses a low-order key in message 1 with the same code', () => {
    const keys = tsProtocol.serverKeysFromSecret(random(64))
    const message = new Uint8Array(48)
    for (const impl of [tsProtocol, rust!])
      expect(outcome(() => impl.responder({ prologue: new Uint8Array(0), staticKey: impl.keyPairFromPrivate(keys.x25519Private) }).readMessage1(message)))
        .toBe('error invalid-key')
  })
})
