/**
 * The protocol functions the client uses, from the WebAssembly build of the
 * Rust protocol crate or from TypeScript (design book, Implementation plan).
 * WebAssembly is the default: then the client and the Rust server run the
 * same protocol code.
 *
 * Both give the same bytes and the same {@link ProtocolError} codes.
 *
 * @module
 */
import
  { loginBinder
  , registrationProofMessage
  , requestMessage
  , signCertificate
  , unwrapIdentity
  , wrapIdentity
  , type SignedRequestParts
  } from '../protocol/accounts.ts'
import type { Certificate } from '../protocol/encoding.ts'
import { decodeResponse, encodeRequest, open, parseEnvelope, seal, type SealedRequest, type SealedResponse } from '../protocol/envelope.ts'
import { ProtocolError } from '../protocol/errors.ts'
import { initiator, type HandshakeResult } from '../protocol/noise.ts'
import { checkFingerprint, checkTransition, fingerprint, srsPrologue, type PublicServerKeys } from '../protocol/server-keys.ts'
import { ed25519PublicKey, ed25519Sign } from './crypto.ts'

/** Which protocol implementation a client uses. */
export type ClientProtocolChoice = 'wasm' | 'ts'

/** The client side of one handshake. */
export type ClientHandshake =
  { /** Write message 1 with a payload. */
    writeMessage1: (payload: Uint8Array) => Uint8Array
  /** Read message 2, returning its payload and the transport keys. */
  , readMessage2: (message: Uint8Array) => { payload: Uint8Array, result: HandshakeResult }
  }

/** Every protocol function the client uses. */
export type ClientProtocol =
  { /** Which implementation this is. */
    implementation: ClientProtocolChoice
  , initiator: (options: { prologue: Uint8Array, responderStatic: Uint8Array }) => ClientHandshake
  , srsPrologue: (keys: PublicServerKeys) => Uint8Array
  , fingerprint: (keys: PublicServerKeys) => string
  , checkFingerprint: (keys: PublicServerKeys, pinned: string) => void
  , checkTransition: (previous: PublicServerKeys, next: PublicServerKeys, stopAt: number, signature: Uint8Array) => void
  , seal: (key: Uint8Array, sid: Uint8Array, n: bigint, plaintext: Uint8Array) => Uint8Array
  , open: (key: Uint8Array, sid: Uint8Array, n: bigint, ciphertext: Uint8Array) => Uint8Array
  , parseEnvelope: (bytes: Uint8Array) => { sid: Uint8Array, n: bigint, ciphertext: Uint8Array }
  , encodeRequest: (request: SealedRequest) => Uint8Array
  , decodeResponse: (bytes: Uint8Array) => SealedResponse
  , registrationProofMessage: (h: Uint8Array, userId: Uint8Array, username: string, identityPublic: Uint8Array) => Uint8Array
  , loginBinder: (sessionKey: Uint8Array, h: Uint8Array, sid: Uint8Array) => Uint8Array
  , wrapIdentity: (options:
      { exportKey: Uint8Array, userId: Uint8Array, identityPublic: Uint8Array
      , identityPrivate: Uint8Array, nonce: Uint8Array }) => Uint8Array
  , unwrapIdentity: (options: { exportKey: Uint8Array, userId: Uint8Array, identityPublic: Uint8Array, wrapped: Uint8Array }) => Uint8Array
  , signCertificate: (identityPrivate: Uint8Array, cert: Certificate) => { certificate: Uint8Array, signature: Uint8Array }
  , requestMessage: (parts: SignedRequestParts) => Uint8Array
  , ed25519PublicKey: (seed: Uint8Array) => Uint8Array
  , ed25519Sign: (message: Uint8Array, seed: Uint8Array) => Uint8Array
  }

/** The TypeScript protocol. */
export const tsClientProtocol: ClientProtocol =
  { implementation: 'ts'
  , initiator: options => {
      const handshake = initiator(options)
      return { writeMessage1: handshake.writeMessage1, readMessage2: handshake.readMessage2 }
    }
  , srsPrologue
  , fingerprint
  , checkFingerprint
  , checkTransition
  , seal
  , open
  , parseEnvelope
  , encodeRequest
  , decodeResponse
  , registrationProofMessage
  , loginBinder
  , wrapIdentity
  , unwrapIdentity
  , signCertificate
  , requestMessage
  , ed25519PublicKey
  , ed25519Sign
  }

/** The generated bindings of the WebAssembly module (`src/client/wasm/`). */
type WasmModule = typeof import('./wasm/srs-protocol-client.js')

/** Run a WebAssembly call, turning its `<code>: <detail>` errors back into `ProtocolError`. */
const call =
  <T>(run: () => T): T => {
    try {
      return run()
    } catch (error) {
      const match = error instanceof Error ? /^([a-z0-9-]+): ([\s\S]*)$/.exec(error.message) : null
      if (match) throw new ProtocolError(match[1]!, match[2]!)
      throw error
    }
  }

/** Pair up a flat list of header names and values. */
const pairs =
  (flat: string[]): [string, string][] => {
    const out: [string, string][] = []
    for (let i = 0; i < flat.length; i += 2) out.push([flat[i]!, flat[i + 1]!])
    return out
  }

/**
 * The Rust protocol, through an initialised WebAssembly module.
 *
 * @param wasm - The bindings, after their module is initialised.
 * @returns The client protocol.
 */
export const wasmClientProtocol =
  (wasm: WasmModule): ClientProtocol => (
    { implementation: 'wasm'
    , initiator: ({ prologue, responderStatic }) => {
        const handshake = call(() => new wasm.Initiator(prologue, responderStatic))
        return (
          { writeMessage1: payload => call(() => handshake.writeMessage1(payload))
          , readMessage2: message => {
              const out = call(() => handshake.readMessage2(message))
              const result =
                { payload: out.payload
                , result:
                    { initiatorToResponder: out.initiatorToResponder
                    , responderToInitiator: out.responderToInitiator
                    , handshakeHash: out.handshakeHash
                    }
                }
              out.free()
              handshake.free()
              return result
            }
          })
      }
    , srsPrologue: keys => call(() => wasm.srsPrologue(keys.x25519, keys.ed25519))
    , fingerprint: keys => call(() => wasm.fingerprint(keys.x25519, keys.ed25519))
    , checkFingerprint: (keys, pinned) => call(() => wasm.checkFingerprint(keys.x25519, keys.ed25519, pinned))
    , checkTransition: (previous, next, stopAt, signature) =>
        call(() => wasm.checkTransition(previous.x25519, previous.ed25519, next.x25519, next.ed25519, stopAt, signature))
    , seal: (key, sid, n, plaintext) => call(() => wasm.seal(key, sid, n, plaintext))
    , open: (key, sid, n, ciphertext) => call(() => wasm.open(key, sid, n, ciphertext))
    , parseEnvelope: bytes => {
        const out = call(() => wasm.parseEnvelope(bytes))
        const parsed = { sid: out.sid, n: out.n, ciphertext: out.ciphertext }
        out.free()
        return parsed
      }
    , encodeRequest: request =>
        call(() => wasm.encodeRequest(request.method, request.path, request.headers.flat(), request.body, request.signature))
    , decodeResponse: bytes => {
        const out = call(() => wasm.decodeResponse(bytes))
        const response = { status: out.status, headers: pairs(out.headers), body: out.body, signature: out.signature }
        out.free()
        return response
      }
    , registrationProofMessage: (h, userId, username, identityPublic) =>
        call(() => wasm.registrationProofMessage(h, userId, username, identityPublic))
    , loginBinder: (sessionKey, h, sid) => call(() => wasm.loginBinder(sessionKey, h, sid))
    , wrapIdentity: o => call(() => wasm.wrapIdentity(o.exportKey, o.userId, o.identityPublic, o.identityPrivate, o.nonce))
    , unwrapIdentity: o => call(() => wasm.unwrapIdentity(o.exportKey, o.userId, o.identityPublic, o.wrapped))
    , signCertificate: (identityPrivate, cert) => {
        const out =
          call(() => wasm.signCertificate(identityPrivate, cert.userId, cert.loginId, cert.sid, cert.h
            , cert.sessionPublic, cert.issuedAt, cert.expiresAt))
        const signed = { certificate: out.certificate, signature: out.signature }
        out.free()
        return signed
      }
    , requestMessage: parts =>
        call(() => wasm.requestMessage(parts.h, parts.sid, parts.n, parts.method, parts.path, parts.contentType, parts.body))
    , ed25519PublicKey: seed => call(() => wasm.ed25519PublicKey(seed))
    , ed25519Sign: (message, seed) => call(() => wasm.ed25519Sign(message, seed))
    })

let loading: Promise<ClientProtocol> | undefined

/**
 * Load the WebAssembly protocol, one time; later calls share it.
 *
 * @returns The WebAssembly protocol.
 * @throws When this runtime has no WebAssembly, or the module does not load.
 */
export const loadWasmProtocol =
  (): Promise<ClientProtocol> => {
    loading ??= (async () => {
      if (typeof WebAssembly !== 'object') throw new Error('this runtime has no WebAssembly')
      const [bindings, { wasmBytes }] =
        await Promise.all([import('./wasm/srs-protocol-client.js'), import('./wasm/srs-protocol-client-bytes.ts')])
      await bindings.default({ module_or_path: wasmBytes() })
      return wasmClientProtocol(bindings)
    })()
    loading.catch(() => { loading = undefined })
    return loading
  }

/**
 * The client protocol for a choice. `wasm` falls back to TypeScript only when
 * the runtime has no WebAssembly at all; a module that fails to load is an error.
 *
 * @param choice - `wasm` (the default) or `ts`.
 * @returns The protocol.
 */
export const clientProtocol =
  async (choice: ClientProtocolChoice = 'wasm'): Promise<ClientProtocol> => {
    if (choice === 'ts') return tsClientProtocol
    if (typeof WebAssembly !== 'object') return tsClientProtocol
    return loadWasmProtocol()
  }
