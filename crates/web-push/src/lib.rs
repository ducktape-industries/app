//! RFC 8291 for Web Push: a message sealed to a subscription's P-256 key and auth secret as RFC 8188's
//! aes128gcm, one record, under a fresh ECDH key and salt of the sender's (ECDH P-256, HKDF-SHA256 and
//! AES-128-GCM from ring).

use ring::rand::SecureRandom as _;
use ring::{aead, agreement, hkdf};

/// The bytes a sealed message adds to its plaintext: the header (salt, record size, key id length, the
/// sender's 65-byte key), the record's delimiter and its AES-GCM tag (RFC 8291 §4, RFC 8188 §2).
pub const OVERHEAD: usize = 16 + 4 + 1 + 65 + 1 + 16;

const RECORD_SIZE: u32 = 4096;

/// `plaintext` sealed to the subscription whose key is `ua_public` (65 bytes, uncompressed) and auth
/// secret `auth`.
pub fn seal(plaintext: &[u8], ua_public: &[u8], auth: &[u8]) -> Result<Vec<u8>, String> {
    let random = ring::rand::SystemRandom::new();
    let ours = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &random)
        .map_err(|_| "no ECDH key")?;
    let public = ours
        .compute_public_key()
        .map_err(|_| "no ECDH public key")?;
    let theirs = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_public);
    let secret = agreement::agree_ephemeral(ours, &theirs, <[u8]>::to_vec)
        .map_err(|_| "the subscription's key does not agree")?;
    let mut salt = [0; 16];
    random.fill(&mut salt).map_err(|_| "no salt")?;
    sealed(
        plaintext,
        (ua_public, auth),
        (public.as_ref(), &secret),
        salt,
    )
}

/// The derivation and the record once the ECDH `secret` between `as_public` and `ua_public` is
/// agreed: what [`seal`] does with its fresh key and `salt`, and what RFC 8291's example checks.
pub fn sealed(
    plaintext: &[u8],
    (ua_public, auth): (&[u8], &[u8]),
    (as_public, secret): (&[u8], &[u8]),
    salt: [u8; 16],
) -> Result<Vec<u8>, String> {
    let info = [b"WebPush: info\0".as_slice(), ua_public, as_public].concat();
    let keyed = hkdf::Salt::new(hkdf::HKDF_SHA256, auth).extract(secret);
    let ikm = expanded(&keyed, &info, 32)?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&ikm);
    let cek = expanded(&prk, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce = expanded(&prk, b"Content-Encoding: nonce\0", 12)?;
    let key = aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| "no AES key")?;
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| "no nonce")?;
    let mut record = plaintext.to_vec();
    record.push(2);
    aead::LessSafeKey::new(key)
        .seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .map_err(|_| "the message did not seal")?;
    let id = u8::try_from(as_public.len()).map_err(|_| "the sender's key is too long")?;
    let mut body = salt.to_vec();
    body.extend(RECORD_SIZE.to_be_bytes());
    body.push(id);
    body.extend(as_public);
    body.extend(record);
    Ok(body)
}

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn expanded(prk: &hkdf::Prk, info: &[u8], length: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0; length];
    prk.expand(&[info], Length(length))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| "HKDF did not expand".to_owned())?;
    Ok(out)
}
