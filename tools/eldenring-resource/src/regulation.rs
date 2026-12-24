//! Elden Ring `regulation.bin` AES-256-CBC decryption.
//! The file stores a 16-byte IV followed by zero-padded AES-256-CBC ciphertext
//! wrapping a DCX (ZSTD from 1.12.1 on, DFLT before) of the game's param BND4.
use openssl::symm::{Cipher, Crypter, Mode};
use thiserror::Error;

/// Published Elden Ring `regulation.bin` AES-256 key (SoulsFormats / WitchyBND).
pub const ER_KEY: [u8; 32] = [
    0x99, 0xbf, 0xfc, 0x36, 0x6a, 0x6b, 0xc8, 0xc6, 0xf5, 0x82, 0x7d, 0x09, 0x36, 0x02, 0xd6, 0x76,
    0xc4, 0x28, 0x92, 0xa0, 0x1c, 0x20, 0x7f, 0xb0, 0x24, 0xd3, 0xaf, 0x4e, 0x49, 0x3f, 0xef, 0x99,
];

#[derive(Debug, Error)]
pub enum RegulationError {
    #[error("encrypted regulation.bin is too short ({0} bytes)")]
    TooShort(usize),
    #[error("encrypted regulation.bin payload length {0} is not a multiple of 16 bytes")]
    BlockLength(usize),
    #[error("regulation.bin AES-256-CBC decryption failed")]
    Decrypt(#[source] openssl::error::ErrorStack),
    #[error("decrypted regulation.bin does not start with a DCX envelope")]
    NotDcx,
}

pub type Result<T> = std::result::Result<T, RegulationError>;

/// Decrypt a retail Elden Ring `regulation.bin` into its DCX envelope
/// (with any trailing zero padding retained for `Dcx::parse`).
pub fn decrypt(input: &[u8]) -> Result<Vec<u8>> {
    decrypt_with_key(&ER_KEY, input)
}

/// Decrypt a `regulation.bin` buffer using an explicit 32-byte AES-256 key.
pub fn decrypt_with_key(key: &[u8; 32], input: &[u8]) -> Result<Vec<u8>> {
    if input.len() < 32 {
        return Err(RegulationError::TooShort(input.len()));
    }
    let (iv, ciphertext) = input.split_at(16);
    if !ciphertext.len().is_multiple_of(16) {
        return Err(RegulationError::BlockLength(ciphertext.len()));
    }
    let mut crypter = Crypter::new(Cipher::aes_256_cbc(), Mode::Decrypt, key, Some(iv))
        .map_err(RegulationError::Decrypt)?;
    crypter.pad(false);
    let mut out = vec![0u8; ciphertext.len() + 16];
    let n = crypter
        .update(ciphertext, &mut out)
        .map_err(RegulationError::Decrypt)?;
    let tail = crypter
        .finalize(&mut out[n..])
        .map_err(RegulationError::Decrypt)?;
    out.truncate(n + tail);
    if !out.starts_with(b"DCX\0") {
        return Err(RegulationError::NotDcx);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt_with_key(key: &[u8; 32], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        let mut padded = plain.to_vec();
        padded.resize(plain.len().next_multiple_of(16), 0);
        let mut crypter =
            Crypter::new(Cipher::aes_256_cbc(), Mode::Encrypt, key, Some(iv)).unwrap();
        crypter.pad(false);
        let mut out = vec![0u8; 16 + padded.len() + 16];
        out[..16].copy_from_slice(iv);
        let n = crypter.update(&padded, &mut out[16..]).unwrap();
        let tail = crypter.finalize(&mut out[16 + n..]).unwrap();
        out.truncate(16 + n + tail);
        out
    }

    #[test]
    fn decrypt_round_trips_and_validates_lengths_and_magic() {
        let key = [0x42; 32];
        let iv = [0x11; 16];
        let mut plain = b"DCX\0payload-bytes-for-test".to_vec();
        let encrypted = encrypt_with_key(&key, &iv, &plain);
        plain.resize(plain.len().next_multiple_of(16), 0);
        assert_eq!(decrypt_with_key(&key, &encrypted).unwrap(), plain);
        assert!(matches!(
            decrypt_with_key(&key, &encrypted[..31]),
            Err(RegulationError::TooShort(31))
        ));
        assert!(matches!(
            decrypt_with_key(&key, &encrypted[..encrypted.len() - 1]),
            Err(RegulationError::BlockLength(_))
        ));
        let wrong_key = [0x99; 32];
        assert!(matches!(
            decrypt_with_key(&wrong_key, &encrypted),
            Err(RegulationError::NotDcx)
        ));
    }
}
