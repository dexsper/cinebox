//! Hashes, HMAC and AES for sites that sign or hide their answers.

use aes::cipher::block_padding::{NoPadding, Pkcs7};
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, StreamCipher};
use aes::{Aes128, Aes192, Aes256};
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

/// Texts are shown to the author of the plugin.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(super) enum CryptoError {
    #[error("{0:?} is not one of md5, sha1, sha256, sha512")]
    UnknownHash(String),

    #[error("{0:?} is not one of cbc, ctr")]
    UnknownMode(String),

    #[error("an AES key has 16, 24 or 32 bytes and the iv has 16")]
    KeyLength,

    #[error("the data cannot be decrypted: wrong key, iv or length")]
    Damaged,
}

/// A key of any length, for HMAC.
#[derive(Clone, Copy)]
pub(super) struct Key<'key>(pub(super) &'key [u8]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Encrypt,
    Decrypt,
}

pub(super) struct Aes<'input> {
    pub(super) mode: &'input str,

    pub(super) key: &'input [u8],

    pub(super) iv: &'input [u8],

    /// With PKCS#7, in CBC only. Without it the data must be a whole number of blocks.
    pub(super) is_padded: bool,
}

impl Aes<'_> {
    pub(super) fn run(&self, direction: Direction, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        match (self.mode, self.key.len()) {
            ("cbc", 16) => self.cbc::<cbc::Encryptor<Aes128>, cbc::Decryptor<Aes128>>(direction, data),
            ("cbc", 24) => self.cbc::<cbc::Encryptor<Aes192>, cbc::Decryptor<Aes192>>(direction, data),
            ("cbc", 32) => self.cbc::<cbc::Encryptor<Aes256>, cbc::Decryptor<Aes256>>(direction, data),
            // Counter mode is its own inverse.
            ("ctr", 16) => self.ctr::<ctr::Ctr128BE<Aes128>>(data),
            ("ctr", 24) => self.ctr::<ctr::Ctr128BE<Aes192>>(data),
            ("ctr", 32) => self.ctr::<ctr::Ctr128BE<Aes256>>(data),
            ("cbc" | "ctr", _) => Err(CryptoError::KeyLength),
            _ => Err(CryptoError::UnknownMode(self.mode.to_owned())),
        }
    }

    fn cbc<E, D>(&self, direction: Direction, data: &[u8]) -> Result<Vec<u8>, CryptoError>
    where
        E: BlockModeEncrypt + KeyIvInit,
        D: BlockModeDecrypt + KeyIvInit,
    {
        match direction {
            Direction::Encrypt => self.encrypt_cbc::<E>(data),
            Direction::Decrypt => self.decrypt_cbc::<D>(data),
        }
    }

    fn encrypt_cbc<E: BlockModeEncrypt + KeyIvInit>(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let cipher = E::new_from_slices(self.key, self.iv).map_err(|_| CryptoError::KeyLength)?;

        if self.is_padded {
            return Ok(cipher.encrypt_padded_vec::<Pkcs7>(data));
        }

        // The cipher itself panics on a part of a block.
        if !data.len().is_multiple_of(E::block_size()) {
            return Err(CryptoError::Damaged);
        }

        Ok(cipher.encrypt_padded_vec::<NoPadding>(data))
    }

    fn decrypt_cbc<D: BlockModeDecrypt + KeyIvInit>(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let cipher = D::new_from_slices(self.key, self.iv).map_err(|_| CryptoError::KeyLength)?;

        if self.is_padded {
            return cipher.decrypt_padded_vec::<Pkcs7>(data).map_err(|_| CryptoError::Damaged);
        }

        cipher.decrypt_padded_vec::<NoPadding>(data).map_err(|_| CryptoError::Damaged)
    }

    fn ctr<C: StreamCipher + KeyIvInit>(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut cipher = C::new_from_slices(self.key, self.iv).map_err(|_| CryptoError::KeyLength)?;
        let mut output = data.to_vec();
        cipher.try_apply_keystream(&mut output).map_err(|_| CryptoError::Damaged)?;

        Ok(output)
    }
}

pub(super) fn hash(algorithm: &str, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    match algorithm {
        "md5" => Ok(Md5::digest(data).to_vec()),
        "sha1" => Ok(Sha1::digest(data).to_vec()),
        "sha256" => Ok(Sha256::digest(data).to_vec()),
        "sha512" => Ok(Sha512::digest(data).to_vec()),
        _ => Err(CryptoError::UnknownHash(algorithm.to_owned())),
    }
}

fn mac<M: Mac + KeyInit>(key: Key<'_>, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let mut mac = <M as KeyInit>::new_from_slice(key.0).map_err(|_| CryptoError::KeyLength)?;
    mac.update(data);

    Ok(mac.finalize().into_bytes().to_vec())
}

pub(super) fn hmac(algorithm: &str, key: Key<'_>, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    match algorithm {
        "md5" => mac::<Hmac<Md5>>(key, data),
        "sha1" => mac::<Hmac<Sha1>>(key, data),
        "sha256" => mac::<Hmac<Sha256>>(key, data),
        "sha512" => mac::<Hmac<Sha512>>(key, data),
        _ => Err(CryptoError::UnknownHash(algorithm.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::binary::to_hex;

    #[test]
    fn known_hashes() {
        assert_eq!(to_hex(&hash("md5", b"abc").unwrap()), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(to_hex(&hash("sha1", b"abc").unwrap()), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert!(to_hex(&hash("sha256", b"abc").unwrap()).starts_with("ba7816bf8f01cfea414140de5dae2223"));
        assert!(to_hex(&hash("sha512", b"abc").unwrap()).starts_with("ddaf35a193617abacc417349ae204131"));
    }

    #[test]
    fn an_unknown_hash_is_refused() {
        assert_eq!(hash("sha3", b""), Err(CryptoError::UnknownHash("sha3".to_owned())));
    }

    #[test]
    fn known_hmac() {
        let key = Key(b"Jefe");
        let data = b"what do ya want for nothing?";

        assert_eq!(to_hex(&hmac("md5", key, data).unwrap()), "750c783e6ab0b503eaa86e310a5db738");
        assert!(to_hex(&hmac("sha256", key, data).unwrap()).starts_with("5bdcc146bf60754e6a042426089575c7"));
    }

    #[test]
    fn known_aes() {
        // From NIST SP 800-38A, F.2.1 and F.5.1.
        let key = [0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c];
        let plain = [0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a];
        let iv: Vec<u8> = (0..16).collect();
        let counter: Vec<u8> = (0xf0..=0xff).collect();

        let cbc = Aes { mode: "cbc", key: &key, iv: &iv, is_padded: false };
        let ctr = Aes { mode: "ctr", key: &key, iv: &counter, is_padded: false };

        assert_eq!(to_hex(&cbc.run(Direction::Encrypt, &plain).unwrap()), "7649abac8119b246cee98e9b12e9197d");
        assert_eq!(to_hex(&ctr.run(Direction::Encrypt, &plain).unwrap()), "874d6191b620e3261bef6864990db6ce");
    }

    #[test]
    fn padding_and_every_key_size_go_both_ways() {
        for (mode, size) in [("cbc", 16), ("cbc", 24), ("cbc", 32), ("ctr", 16), ("ctr", 24), ("ctr", 32)] {
            let aes = Aes { mode, key: &vec![7; size], iv: &[9; 16], is_padded: true };
            let hidden = aes.run(Direction::Encrypt, b"short text").unwrap();

            assert_eq!(aes.run(Direction::Decrypt, &hidden).unwrap(), b"short text", "{mode} {size}");
        }
    }

    #[test]
    fn wrong_input_is_an_error() {
        let aes = |mode, size| Aes { mode, key: &[1; 32][..size], iv: &[0; 16], is_padded: false };

        assert_eq!(aes("cbc", 15).run(Direction::Encrypt, b""), Err(CryptoError::KeyLength));
        assert_eq!(aes("gcm", 16).run(Direction::Encrypt, b""), Err(CryptoError::UnknownMode("gcm".to_owned())));
        assert_eq!(aes("cbc", 16).run(Direction::Encrypt, b"abc"), Err(CryptoError::Damaged));
        assert_eq!(aes("cbc", 16).run(Direction::Decrypt, b"abc"), Err(CryptoError::Damaged));
    }
}
