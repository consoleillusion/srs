//! The Noise handshake `Noise_NK_25519_ChaChaPoly_BLAKE2s` and its transport
//! cipher (design book, Transport), as in `src/protocol/noise.ts`. Built
//! directly on audited primitives rather than a Noise library, so it can
//! refuse low-order keys and hand the split keys to the envelope layer; the
//! published Noise test vectors in `conformance/protocol/noise/` check it.

use blake2::{Blake2s256, Digest};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use hmac::{Mac, SimpleHmac};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{ProtocolError, Result};

/// The full Noise protocol name.
pub const PROTOCOL_NAME: &[u8] = b"Noise_NK_25519_ChaChaPoly_BLAKE2s";
const HASHLEN: usize = 32;
const DHLEN: usize = 32;
const TAGLEN: usize = 16;
/// The largest nonce a cipher key may use; 2^64 - 1 is reserved by Noise.
pub const MAX_NONCE: u64 = u64::MAX - 1;

/// An X25519 key pair.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct KeyPair {
    /// The private key, 32 bytes.
    pub private_key: [u8; 32],
    /// The public key, 32 bytes.
    pub public_key: [u8; 32],
}

impl KeyPair {
    /// The key pair for a private key.
    pub fn from_private(private_key: [u8; 32]) -> Self {
        let public_key = PublicKey::from(&StaticSecret::from(private_key)).to_bytes();
        Self {
            private_key,
            public_key,
        }
    }

    /// A new random key pair.
    pub fn generate() -> Result<Self> {
        let mut private_key = [0u8; 32];
        getrandom::getrandom(&mut private_key)
            .map_err(|_| ProtocolError::new("random-failed", "no random source"))?;
        Ok(Self::from_private(private_key))
    }

    fn dh(&self, public_key: &[u8]) -> Result<[u8; 32]> {
        let public_key: [u8; 32] = public_key
            .try_into()
            .map_err(|_| ProtocolError::new("invalid-key", "invalid X25519 public key"))?;
        let shared =
            StaticSecret::from(self.private_key).diffie_hellman(&PublicKey::from(public_key));
        if !shared.was_contributory() {
            return Err(ProtocolError::new(
                "invalid-key",
                "low-order X25519 public key",
            ));
        }
        Ok(shared.to_bytes())
    }
}

fn chacha_nonce(n: u64) -> Result<[u8; 12]> {
    if n > MAX_NONCE {
        return Err(ProtocolError::new(
            "nonce-exhausted",
            "cipher nonce out of range",
        ));
    }
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&n.to_le_bytes());
    Ok(nonce)
}

/// ChaCha20-Poly1305 with an explicit Noise nonce.
pub fn encrypt_with_nonce(key: &[u8; 32], n: u64, ad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce = chacha_nonce(n)?;
    ChaCha20Poly1305::new(key.into())
        .encrypt(
            &nonce.into(),
            Payload {
                msg: plaintext,
                aad: ad,
            },
        )
        .map_err(|_| ProtocolError::new("encrypt-failed", "encryption failed"))
}

/// Open ChaCha20-Poly1305 with an explicit Noise nonce.
///
/// Fails with `decrypt-failed` when the message does not authenticate.
pub fn decrypt_with_nonce(key: &[u8; 32], n: u64, ad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
    let nonce = chacha_nonce(n)?;
    ChaCha20Poly1305::new(key.into())
        .decrypt(
            &nonce.into(),
            Payload {
                msg: ciphertext,
                aad: ad,
            },
        )
        .map_err(|_| ProtocolError::new("decrypt-failed", "message authentication failed"))
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <SimpleHmac<Blake2s256> as Mac>::new_from_slice(key).expect("any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn hkdf(chaining_key: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut temp = hmac(chaining_key, &[ikm]);
    let out1 = hmac(&temp, &[&[1]]);
    let out2 = hmac(&temp, &[&out1, &[2]]);
    temp.zeroize();
    (out1, out2)
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Blake2s256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct SymmetricState {
    ck: [u8; 32],
    h: [u8; 32],
    k: Option<[u8; 32]>,
    n: u64,
}

impl SymmetricState {
    fn new(prologue: &[u8], responder_static: &[u8]) -> Self {
        let mut h = [0u8; HASHLEN];
        if PROTOCOL_NAME.len() <= HASHLEN {
            h[..PROTOCOL_NAME.len()].copy_from_slice(PROTOCOL_NAME);
        } else {
            h = hash(&[PROTOCOL_NAME]);
        }
        let mut state = Self {
            ck: h,
            h,
            k: None,
            n: 0,
        };
        state.mix_hash(prologue);
        state.mix_hash(responder_static);
        state
    }

    fn mix_key(&mut self, ikm: &[u8]) {
        let (ck, k) = hkdf(&self.ck, ikm);
        self.ck = ck;
        self.k = Some(k);
        self.n = 0;
    }

    fn mix_hash(&mut self, data: &[u8]) {
        self.h = hash(&[&self.h, data]);
    }

    fn encrypt_and_hash(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let ciphertext = match self.k {
            Some(k) => {
                let out = encrypt_with_nonce(&k, self.n, &self.h, plaintext)?;
                self.n += 1;
                out
            }
            None => plaintext.to_vec(),
        };
        self.mix_hash(&ciphertext);
        Ok(ciphertext)
    }

    fn decrypt_and_hash(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        let plaintext = match self.k {
            Some(k) => {
                let out = decrypt_with_nonce(&k, self.n, &self.h, ciphertext)?;
                self.n += 1;
                out
            }
            None => ciphertext.to_vec(),
        };
        self.mix_hash(ciphertext);
        Ok(plaintext)
    }

    fn finish(&self) -> HandshakeResult {
        let (initiator_to_responder, responder_to_initiator) = hkdf(&self.ck, &[]);
        HandshakeResult {
            initiator_to_responder,
            responder_to_initiator,
            handshake_hash: self.h,
        }
    }
}

/// The keys a finished handshake gives both sides.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct HandshakeResult {
    /// Key for messages from the initiator (client) to the responder (server).
    pub initiator_to_responder: [u8; 32],
    /// Key for messages from the responder to the initiator.
    pub responder_to_initiator: [u8; 32],
    /// The handshake hash, which binds logins to the channel.
    pub handshake_hash: [u8; 32],
}

fn out_of_order(message: &str) -> ProtocolError {
    ProtocolError::new("out-of-order", message)
}

/// The client side of the handshake.
pub struct Initiator {
    state: SymmetricState,
    responder_static: [u8; 32],
    e: KeyPair,
    step: u8,
}

impl Initiator {
    /// Start a handshake with a pinned server key. `ephemeral` is for tests;
    /// without it a fresh key is made.
    ///
    /// Fails with `invalid-length` when the server key is not 32 bytes.
    pub fn new(
        prologue: &[u8],
        responder_static: &[u8],
        ephemeral: Option<KeyPair>,
    ) -> Result<Self> {
        let responder_static: [u8; 32] = responder_static.try_into().map_err(|_| {
            ProtocolError::new("invalid-length", "responder static key must be 32 bytes")
        })?;
        let e = match ephemeral {
            Some(e) => e,
            None => KeyPair::generate()?,
        };
        Ok(Self {
            state: SymmetricState::new(prologue, &responder_static),
            responder_static,
            e,
            step: 0,
        })
    }

    /// Write message 1 (`e, es`) carrying a payload.
    pub fn write_message_1(&mut self, payload: &[u8]) -> Result<Vec<u8>> {
        if self.step != 0 {
            return Err(out_of_order("message 1 already written"));
        }
        self.step = 1;
        self.state.mix_hash(&self.e.public_key);
        let es = self.e.dh(&self.responder_static)?;
        self.state.mix_key(&es);
        Ok([
            &self.e.public_key[..],
            &self.state.encrypt_and_hash(payload)?,
        ]
        .concat())
    }

    /// Read message 2 (`e, ee`), returning its payload and the session keys.
    pub fn read_message_2(&mut self, message: &[u8]) -> Result<(Vec<u8>, HandshakeResult)> {
        if self.step != 1 {
            return Err(out_of_order("message 2 read out of order"));
        }
        self.step = 2;
        if message.len() < DHLEN + TAGLEN {
            return Err(ProtocolError::new(
                "invalid-length",
                "handshake message 2 is too short",
            ));
        }
        let (re, rest) = message.split_at(DHLEN);
        self.state.mix_hash(re);
        let ee = self.e.dh(re)?;
        self.state.mix_key(&ee);
        let payload = self.state.decrypt_and_hash(rest)?;
        Ok((payload, self.state.finish()))
    }
}

/// The server side of the handshake.
pub struct Responder {
    state: SymmetricState,
    static_key: KeyPair,
    e: KeyPair,
    re: Option<[u8; 32]>,
    step: u8,
}

impl Responder {
    /// Start a handshake with the server's static key. `ephemeral` is for
    /// tests; without it a fresh key is made.
    pub fn new(prologue: &[u8], static_key: KeyPair, ephemeral: Option<KeyPair>) -> Result<Self> {
        let e = match ephemeral {
            Some(e) => e,
            None => KeyPair::generate()?,
        };
        Ok(Self {
            state: SymmetricState::new(prologue, &static_key.public_key),
            static_key,
            e,
            re: None,
            step: 0,
        })
    }

    /// Read message 1, returning its payload.
    pub fn read_message_1(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        if self.step != 0 {
            return Err(out_of_order("message 1 already read"));
        }
        self.step = 1;
        if message.len() < DHLEN + TAGLEN {
            return Err(ProtocolError::new(
                "invalid-length",
                "handshake message 1 is too short",
            ));
        }
        let (re, rest) = message.split_at(DHLEN);
        self.state.mix_hash(re);
        let es = self.static_key.dh(re)?;
        self.state.mix_key(&es);
        self.re = Some(re.try_into().expect("32 bytes"));
        self.state.decrypt_and_hash(rest)
    }

    /// Write message 2 carrying a payload, returning it and the session keys.
    pub fn write_message_2(&mut self, payload: &[u8]) -> Result<(Vec<u8>, HandshakeResult)> {
        let (1, Some(re)) = (self.step, self.re) else {
            return Err(out_of_order("message 2 written out of order"));
        };
        self.step = 2;
        self.state.mix_hash(&self.e.public_key);
        let ee = self.e.dh(&re)?;
        self.state.mix_key(&ee);
        let message = [
            &self.e.public_key[..],
            &self.state.encrypt_and_hash(payload)?,
        ]
        .concat();
        Ok((message, self.state.finish()))
    }
}
