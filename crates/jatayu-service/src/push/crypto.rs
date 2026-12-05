//! The two pieces of cryptography a Web Push needs, on `ring` (already in
//! the build as rustls's provider, and used for backups' signatures):
//!
//! - **The message, sealed for one phone** -- RFC 8291's `aes128gcm`: an
//!   ephemeral P-256 key agreed with the key the phone's browser made when
//!   it subscribed, mixed with its 16-byte authentication secret, then
//!   AES-128-GCM. Only that browser can read it; Apple's or Google's push
//!   service carries bytes it cannot open.
//! - **Who is sending** -- RFC 8292's VAPID: a JWT signed with this vault's
//!   own P-256 key (ES256), whose public half the browser was handed when it
//!   subscribed. The push service accepts a message for a subscription only
//!   when it is signed by the key the subscription was made with, so a
//!   leaked push address is no use to anybody else.
//!
//! No Apple or Google account is involved: the key is made here.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

/// The record size written in the header. A push is one record, far below
/// it; 4096 is what every implementation writes.
const RECORD_SIZE: u32 = 4096;

/// How long a VAPID token is good for. RFC 8292 allows up to a day; Apple
/// refuses one further out than an hour beyond that, and a fresh token per
/// push costs one signature.
const TOKEN_SECONDS: i64 = 12 * 60 * 60;

/// An uncompressed P-256 public key: 0x04, then x and y.
const PUBLIC_KEY_LEN: usize = 65;

/// A length for `ring`'s HKDF to expand to.
struct Len(usize);

impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF-SHA-256: extract with `salt` from `ikm`, expand `info` to `N` bytes.
fn hkdf<const N: usize>(salt: &[u8], ikm: &[u8], info: &[&[u8]]) -> [u8; N] {
    let prk = Salt::new(HKDF_SHA256, salt).extract(ikm);
    let mut out = [0u8; N];
    prk.expand(info, Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .expect("HKDF-SHA-256 expands to at most 255 blocks, and these are one");
    out
}

/// Decode base64url, with or without padding -- and the standard alphabet
/// too, which a few browsers' `getKey()` round trips produce.
pub(crate) fn decode_b64(text: &str) -> Option<Vec<u8>> {
    let cleaned: String = text
        .trim()
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            c => c,
        })
        .collect();
    URL_SAFE_NO_PAD.decode(cleaned).ok()
}

pub(crate) fn encode_b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Seal `plaintext` for the browser whose subscription keys are `ua_public`
/// (its P-256 key, uncompressed) and `auth` (its 16-byte secret): the whole
/// request body, header and ciphertext.
pub(crate) fn encrypt(ua_public: &[u8], auth: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    if ua_public.len() != PUBLIC_KEY_LEN || ua_public[0] != 0x04 {
        return Err("the phone's push key is not a P-256 public key".into());
    }
    if auth.len() != 16 {
        return Err("the phone's push secret is not 16 bytes".into());
    }
    let rng = SystemRandom::new();
    let ephemeral = EphemeralPrivateKey::generate(&ECDH_P256, &rng)
        .map_err(|_| "could not make a key for the push".to_string())?;
    let as_public = ephemeral
        .compute_public_key()
        .map_err(|_| "could not make a key for the push".to_string())?
        .as_ref()
        .to_vec();
    let ecdh_secret =
        agree_ephemeral(ephemeral, &UnparsedPublicKey::new(&ECDH_P256, ua_public), |s| s.to_vec())
            .map_err(|_| "the phone's push key was refused".to_string())?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| "could not make a salt for the push".to_string())?;
    Ok(seal(&ecdh_secret, ua_public, &as_public, auth, &salt, plaintext))
}

/// RFC 8291 section 3.4 and RFC 8188, from the agreed secret on: split out
/// so the RFC's own worked example (Appendix A) pins every step but the
/// random ones.
fn seal(
    ecdh_secret: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
    auth: &[u8],
    salt: &[u8; 16],
    plaintext: &[u8],
) -> Vec<u8> {
    let ikm: [u8; 32] = hkdf(auth, ecdh_secret, &[b"WebPush: info\0", ua_public, as_public]);
    let cek: [u8; 16] = hkdf(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"]);
    let nonce: [u8; 12] = hkdf(salt, &ikm, &[b"Content-Encoding: nonce\0"]);

    // One record, the last: the text, then the delimiter 0x02, no padding.
    let mut record = Vec::with_capacity(plaintext.len() + 1 + 16);
    record.extend_from_slice(plaintext);
    record.push(0x02);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).expect("a 16-byte key"));
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut record)
        .expect("one record is far below AES-GCM's limit");

    let mut body = Vec::with_capacity(16 + 4 + 1 + as_public.len() + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    body
}

/// This vault's signing key, for VAPID.
pub(crate) struct Vapid {
    pair: EcdsaKeyPair,
}

impl Vapid {
    /// A new key, as the PKCS#8 document to keep.
    pub(crate) fn generate() -> Result<Vec<u8>, String> {
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .map(|doc| doc.as_ref().to_vec())
            .map_err(|_| "could not make a key for push notifications".to_string())
    }

    pub(crate) fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, String> {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &SystemRandom::new())
            .map(|pair| Self { pair })
            .map_err(|_| "the key for push notifications could not be read".to_string())
    }

    /// The public half, base64url: what a browser subscribes with
    /// (`applicationServerKey`), and the `k` of every request.
    pub(crate) fn public_key(&self) -> String {
        encode_b64(self.pair.public_key().as_ref())
    }

    /// The `Authorization` header for a push to `audience` (the push
    /// service's origin, `https://host`), saying `subject` is who to contact.
    pub(crate) fn authorization(
        &self,
        audience: &str,
        subject: &str,
        now: jiff::Timestamp,
    ) -> Result<String, String> {
        let header = encode_b64(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({
            "aud": audience,
            "exp": now.as_second() + TOKEN_SECONDS,
            "sub": subject,
        });
        let claims = encode_b64(claims.to_string().as_bytes());
        let signing_input = format!("{header}.{claims}");
        let signature = self
            .pair
            .sign(&SystemRandom::new(), signing_input.as_bytes())
            .map_err(|_| "could not sign the push".to_string())?;
        let token = format!("{signing_input}.{}", encode_b64(signature.as_ref()));
        Ok(format!("vapid t={token}, k={}", self.public_key()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as VerifyKey};

    fn b64(s: &str) -> Vec<u8> {
        decode_b64(&s.split_whitespace().collect::<String>()).unwrap()
    }

    /// RFC 8291, Appendix A: every value from the agreed secret on.
    #[test]
    fn a_push_is_sealed_exactly_as_the_rfcs_worked_example() {
        let plaintext = b64("V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24");
        let as_public = b64("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIg
            Dll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        let ua_public = b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-
            JvLexhqUzORcx aOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let auth = b64("BTBZMqHH6r4Tts7J_aSIgg");
        let ecdh_secret = b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");

        let ikm: [u8; 32] =
            hkdf(&auth, &ecdh_secret, &[b"WebPush: info\0", &ua_public, &as_public]);
        assert_eq!(ikm.to_vec(), b64("S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg"));
        let cek: [u8; 16] = hkdf(&salt, &ikm, &[b"Content-Encoding: aes128gcm\0"]);
        assert_eq!(cek.to_vec(), b64("oIhVW04MRdy2XN9CiKLxTg"));
        let nonce: [u8; 12] = hkdf(&salt, &ikm, &[b"Content-Encoding: nonce\0"]);
        assert_eq!(nonce.to_vec(), b64("4h_95klXJ5E_qnoN"));

        let body = seal(&ecdh_secret, &ua_public, &as_public, &auth, &salt, &plaintext);
        let header = b64("DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z 9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml
            mlMoZIIgDll6e3vCYLocInmYWAmS6Tlz AC8wEqKK6PBru3jl7A8");
        assert_eq!(header.len(), 86);
        assert_eq!(&body[..86], &header[..]);
        let ciphertext = b64("8pfeW0KbunFT06SuDKoJH9Ql87S1QUrd irN6GcG7sFz1y1sqLgVi1VhjVkHsUoEs
            bI_0LpXMuGvnzQ");
        assert_eq!(&body[86..], &ciphertext[..]);
    }

    /// The other end of the agreement, done the way a browser does it: the
    /// key it made, the server's key from the header, the same derivation.
    #[test]
    fn a_browser_holding_the_subscription_keys_can_open_what_is_sealed() {
        let rng = SystemRandom::new();
        let browser = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_public = browser.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0u8; 16];
        rng.fill(&mut auth).unwrap();
        let text = br#"{"kind":"notice","title":"Hello"}"#;

        let body = encrypt(&ua_public, &auth, text).unwrap();
        let salt = &body[..16];
        assert_eq!(u32::from_be_bytes(body[16..20].try_into().unwrap()), RECORD_SIZE);
        let id_len = body[20] as usize;
        assert_eq!(id_len, PUBLIC_KEY_LEN);
        let as_public = &body[21..21 + id_len];
        let ecdh = agree_ephemeral(browser, &UnparsedPublicKey::new(&ECDH_P256, as_public), |s| {
            s.to_vec()
        })
        .unwrap();
        let ikm: [u8; 32] = hkdf(&auth, &ecdh, &[b"WebPush: info\0", &ua_public, as_public]);
        let cek: [u8; 16] = hkdf(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"]);
        let nonce: [u8; 12] = hkdf(salt, &ikm, &[b"Content-Encoding: nonce\0"]);
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).unwrap());
        let mut record = body[21 + id_len..].to_vec();
        let opened = key
            .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut record)
            .unwrap();
        assert_eq!(opened.last(), Some(&0x02), "the last record's delimiter");
        assert_eq!(&opened[..opened.len() - 1], text);
    }

    #[test]
    fn a_key_that_is_not_a_browsers_is_refused_before_anything_is_sent() {
        assert!(encrypt(&[4u8; 64], &[0u8; 16], b"x").is_err());
        assert!(encrypt(&[5u8; 65], &[0u8; 16], b"x").is_err());
        let rng = SystemRandom::new();
        let browser = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_public = browser.compute_public_key().unwrap().as_ref().to_vec();
        assert!(encrypt(&ua_public, &[0u8; 15], b"x").is_err());
    }

    #[test]
    fn the_token_names_the_push_service_and_verifies_under_the_public_key() {
        let vapid = Vapid::from_pkcs8(&Vapid::generate().unwrap()).unwrap();
        let now = jiff::Timestamp::from_second(1_800_000_000).unwrap();
        let auth =
            vapid.authorization("https://web.push.apple.com", "https://example.org", now).unwrap();
        let (t, k) = auth.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(k, vapid.public_key());
        let mut parts = t.split('.');
        let (h, c, sig) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let claims: serde_json::Value = serde_json::from_slice(&decode_b64(c).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["sub"], "https://example.org");
        assert_eq!(claims["exp"], 1_800_000_000 + TOKEN_SECONDS);
        let header: serde_json::Value = serde_json::from_slice(&decode_b64(h).unwrap()).unwrap();
        assert_eq!(header["alg"], "ES256");
        let public = decode_b64(k).unwrap();
        assert_eq!(public.len(), PUBLIC_KEY_LEN);
        VerifyKey::new(&ECDSA_P256_SHA256_FIXED, &public)
            .verify(format!("{h}.{c}").as_bytes(), &decode_b64(sig).unwrap())
            .expect("an ES256 signature over header.claims");
    }

    #[test]
    fn base64_with_padding_or_the_standard_alphabet_still_decodes() {
        assert_eq!(decode_b64("BTBZMqHH6r4Tts7J_aSIgg"), decode_b64("BTBZMqHH6r4Tts7J/aSIgg=="));
        assert!(decode_b64("not base64!").is_none());
    }
}
