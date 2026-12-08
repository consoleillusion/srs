/**
 * The protocol functions the server uses, from TypeScript or from Rust, as
 * the `SRS_IMPL_PROTOCOL` setting says (design book, Implementation plan).
 * `ts` is the default. With `rust`, the native module must be built
 * (`bun run build:native`) or the server does not start.
 *
 * Both give the same bytes and the same `ProtocolError` codes; the server
 * imports these instead of `src/protocol/` directly. The browser client
 * keeps importing `src/protocol/`.
 *
 * @module
 */
import { ed25519Sign, ed25519Verify, signingMessage, type SigningParts } from '../client/crypto.ts'
import { loginBinder, registrationProofMessage, requestMessage, verifyCertificate, type SignedRequestParts } from '../protocol/accounts.ts'
import { decodeCertificate, splitLengthPrefixed, type Certificate } from '../protocol/encoding.ts'
import { decodeRequest, encodeResponse, open, parseEnvelope, seal, type SealedRequest, type SealedResponse } from '../protocol/envelope.ts'
import { ProtocolError } from '../protocol/errors.ts'
import { keyPairFromPrivate, responder, type HandshakeResult, type KeyPair } from '../protocol/noise.ts'
import { createReplayWindow, type ReplayWindow } from '../protocol/replay.ts'
import { checkTransition, serverKeysFromSecret, srsPrologue, transitionMessage, type PublicServerKeys, type ServerKeys } from '../protocol/server-keys.ts'
import { loadNative, nativeFileName, type NativeModule } from './index.ts'

/** The server side of one handshake. */
export type ServerHandshake =
  { /** Read message 1, returning its payload. */
    readMessage1: (message: Uint8Array) => Uint8Array
  /** Write message 2 carrying a payload. */
  , writeMessage2: (payload: Uint8Array) => { message: Uint8Array, result: HandshakeResult }
  }

/** Every protocol function the server uses. */
export type ServerProtocol =
  { /** Which implementation this is. */
    implementation: 'ts' | 'rust'
  , keyPairFromPrivate: (privateKey: Uint8Array) => KeyPair
  , responder: (options: { prologue: Uint8Array, staticKey: KeyPair }) => ServerHandshake
  , srsPrologue: (keys: PublicServerKeys) => Uint8Array
  , serverKeysFromSecret: (secret: Uint8Array) => ServerKeys
  , transitionMessage: (previous: PublicServerKeys, next: PublicServerKeys, stopAt: number) => Uint8Array
  , checkTransition: (previous: PublicServerKeys, next: PublicServerKeys, stopAt: number, signature: Uint8Array) => void
  , parseEnvelope: (bytes: Uint8Array) => { sid: Uint8Array, n: bigint, ciphertext: Uint8Array }
  , seal: (key: Uint8Array, sid: Uint8Array, n: bigint, plaintext: Uint8Array) => Uint8Array
  , open: (key: Uint8Array, sid: Uint8Array, n: bigint, ciphertext: Uint8Array) => Uint8Array
  , decodeRequest: (bytes: Uint8Array) => SealedRequest
  , encodeResponse: (response: SealedResponse) => Uint8Array
  , splitLengthPrefixed: (bytes: Uint8Array, count: number) => Uint8Array[]
  , decodeCertificate: (bytes: Uint8Array) => Certificate
  , registrationProofMessage: (h: Uint8Array, userId: Uint8Array, username: string, identityPublic: Uint8Array) => Uint8Array
  , loginBinder: (sessionKey: Uint8Array, h: Uint8Array, sid: Uint8Array) => Uint8Array
  , verifyCertificate: (identityPublic: Uint8Array, certificate: Uint8Array, signature: Uint8Array) => boolean
  , requestMessage: (parts: SignedRequestParts) => Uint8Array
  , ed25519Verify: (signature: Uint8Array, message: Uint8Array, publicKey: Uint8Array) => boolean
  , ed25519Sign: (message: Uint8Array, seed: Uint8Array) => Uint8Array
  , signingMessage: (parts: SigningParts) => Uint8Array
  , createReplayWindow: () => ReplayWindow
  }

/** The TypeScript protocol. */
export const tsProtocol: ServerProtocol =
  { implementation: 'ts'
  , keyPairFromPrivate
  , responder: options => {
      const handshake = responder(options)
      return { readMessage1: handshake.readMessage1, writeMessage2: handshake.writeMessage2 }
    }
  , srsPrologue
  , serverKeysFromSecret
  , transitionMessage
  , checkTransition
  , parseEnvelope
  , seal
  , open
  , decodeRequest
  , encodeResponse
  , splitLengthPrefixed
  , decodeCertificate
  , registrationProofMessage
  , loginBinder
  , verifyCertificate
  , requestMessage
  , ed25519Verify
  , ed25519Sign
  , signingMessage
  , createReplayWindow
  }

/** A plain copy, so callers never hold a Node `Buffer` (whose `slice` shares memory). */
const bytes = (value: Uint8Array): Uint8Array => new Uint8Array(value)

/** Run a native call, turning its `<code>: <detail>` errors back into `ProtocolError`. */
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

/** The Rust protocol, through the native module. */
export const rustProtocol =
  (native: NativeModule): ServerProtocol => (
    { implementation: 'rust'
    , keyPairFromPrivate: privateKey =>
        ({ privateKey, publicKey: bytes(call(() => native.x25519PublicKey(privateKey))) })
    , responder: ({ prologue, staticKey }) => {
        const handshake = call(() => new native.NoiseResponder(prologue, staticKey.privateKey))
        return (
          { readMessage1: message => bytes(call(() => handshake.readMessage1(message)))
          , writeMessage2: payload => {
              const out = call(() => handshake.writeMessage2(payload))
              return (
                { message: bytes(out.message)
                , result:
                    { initiatorToResponder: bytes(out.initiatorToResponder)
                    , responderToInitiator: bytes(out.responderToInitiator)
                    , handshakeHash: bytes(out.handshakeHash)
                    }
                })
            }
          })
      }
    , srsPrologue: keys => bytes(call(() => native.srsPrologue(keys.x25519, keys.ed25519)))
    , serverKeysFromSecret: secret => {
        const keys = call(() => native.serverKeysFromSecret(secret))
        return (
          { x25519: bytes(keys.x25519)
          , ed25519: bytes(keys.ed25519)
          , x25519Private: bytes(keys.x25519Private)
          , ed25519Private: bytes(keys.ed25519Private)
          , fingerprint: keys.fingerprint
          })
      }
    , transitionMessage: (previous, next, stopAt) =>
        bytes(call(() => native.transitionMessage(previous.x25519, previous.ed25519, next.x25519, next.ed25519, stopAt)))
    , checkTransition: (previous, next, stopAt, signature) =>
        call(() => native.checkTransition(previous.x25519, previous.ed25519, next.x25519, next.ed25519, stopAt, signature))
    , parseEnvelope: envelope => {
        const parsed = call(() => native.parseEnvelope(envelope))
        return { sid: bytes(parsed.sid), n: parsed.n, ciphertext: bytes(parsed.ciphertext) }
      }
    , seal: (key, sid, n, plaintext) => bytes(call(() => native.seal(key, sid, n, plaintext)))
    , open: (key, sid, n, ciphertext) => bytes(call(() => native.open(key, sid, n, ciphertext)))
    , decodeRequest: plaintext => {
        const request = call(() => native.decodeRequest(plaintext))
        return (
          { method: request.method
          , path: request.path
          , headers: request.headers as [string, string][]
          , body: bytes(request.body)
          , signature: bytes(request.signature)
          })
      }
    , encodeResponse: response =>
        bytes(call(() => native.encodeResponse(response.status, response.headers, response.body, response.signature)))
    , splitLengthPrefixed: (fields, count) => call(() => native.splitLengthPrefixed(fields, count)).map(bytes)
    , decodeCertificate: certificate => {
        const cert = call(() => native.decodeCertificate(certificate))
        return (
          { userId: bytes(cert.userId)
          , loginId: bytes(cert.loginId)
          , sid: bytes(cert.sid)
          , h: bytes(cert.h)
          , sessionPublic: bytes(cert.sessionPublic)
          , issuedAt: cert.issuedAt
          , expiresAt: cert.expiresAt
          })
      }
    , registrationProofMessage: (h, userId, username, identityPublic) =>
        bytes(call(() => native.registrationProofMessage(h, userId, username, identityPublic)))
    , loginBinder: (sessionKey, h, sid) => bytes(call(() => native.loginBinder(sessionKey, h, sid)))
    , verifyCertificate: (identityPublic, certificate, signature) =>
        native.verifyCertificate(identityPublic, certificate, signature)
    , requestMessage: parts =>
        bytes(call(() => native.requestMessage(parts.h, parts.sid, parts.n, parts.method, parts.path, parts.contentType, parts.body)))
    , ed25519Verify: (signature, message, publicKey) => native.ed25519Verify(signature, message, publicKey)
    , ed25519Sign: (message, seed) => bytes(call(() => native.ed25519Sign(message, seed)))
    , signingMessage: parts =>
        bytes(native.signingMessage(parts.method, parts.path, parts.sessionId, parts.timestamp, parts.nonce, parts.body))
    , createReplayWindow: () => {
        const window = new native.ReplayWindow()
        return { fresh: n => n >= 0n && window.fresh(n), accept: n => call(() => window.accept(n)) }
      }
    })

/**
 * The protocol chosen by a setting.
 *
 * @param setting - The value of `SRS_IMPL_PROTOCOL`; empty means `ts`.
 * @throws When the setting is not `ts` or `rust`, or is `rust` and the native module is not built.
 */
export const chooseProtocol =
  (setting: string | undefined): ServerProtocol => {
    const choice = setting === undefined || setting === '' ? 'ts' : setting
    if (choice === 'ts') return tsProtocol
    if (choice !== 'rust') throw new Error(`SRS_IMPL_PROTOCOL must be ts or rust, not ${JSON.stringify(setting)}`)
    const native = loadNative()
    if (!native)
      throw new Error(`SRS_IMPL_PROTOCOL=rust needs native/${nativeFileName()}: run \`bun run build:native\``)
    return rustProtocol(native)
  }

/** The protocol this process uses, chosen once at start from `SRS_IMPL_PROTOCOL`. */
export const protocol: ServerProtocol = chooseProtocol(process.env.SRS_IMPL_PROTOCOL)
