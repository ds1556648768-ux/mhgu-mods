//! The PC archive signs directory blocks with message recovery. This is a
//! format reader, not an authenticity guarantee for the BHD or its BDT.
use super::{Bhd5Error, Result};
use openssl::{
    pkey::PKey,
    pkey_ctx::PkeyCtx,
    rsa::{Padding, Rsa},
};
use std::borrow::Cow;

// Published Elden Ring verification keys, UXM-Selective-Unpack, ArchiveKeys.cs
// https://github.com/Nordgaren/UXM-Selective-Unpack/blob/9501be87e272b6dae55e60a13c3f4753ca6fb3bb/UXM/ArchiveKeys.cs#L148-L217
const DATA0: &[u8] = include_bytes!("keys/data0.pem");
const DATA1: &[u8] = include_bytes!("keys/data1.pem");
const DATA2: &[u8] = include_bytes!("keys/data2.pem");
const DATA3: &[u8] = include_bytes!("keys/data3.pem");
const DLC: &[u8] = include_bytes!("keys/dlc.pem");
const BLOCK: usize = 256;
const PAYLOAD: usize = BLOCK - 1;

fn public_key_for(name: &str) -> Option<&'static [u8]> {
    let filename = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match filename.to_ascii_lowercase().as_str() {
        "data0.bhd" => Some(DATA0),
        "data1.bhd" => Some(DATA1),
        "data2.bhd" => Some(DATA2),
        "data3.bhd" => Some(DATA3),
        "dlc.bhd" | "sd.bhd" | "sd_dlc02.bhd" => Some(DLC),
        _ => None,
    }
}

/// Borrow a plain directory or read the message from a signed retail Elden Ring BHD
/// (Data0..Data3, DLC, sd, sd_dlc02). The returned bytes start at the BHD5 header.
pub fn index_bytes<'a>(name: &str, input: &'a [u8]) -> Result<Cow<'a, [u8]>> {
    if input.starts_with(b"BHD5") {
        return Ok(Cow::Borrowed(input));
    }
    let Some(key) = public_key_for(name) else {
        return Err(Bhd5Error::NotPlain);
    };
    if input.len() < BLOCK {
        return Err(Bhd5Error::NotPlain);
    }
    Ok(Cow::Owned(recover(input, key)?))
}

fn recover(input: &[u8], public_key: &[u8]) -> Result<Vec<u8>> {
    let (blocks, remainder) = input.as_chunks::<BLOCK>();
    if blocks.is_empty() || !remainder.is_empty() {
        return Err(Bhd5Error::BlockLength(input.len()));
    }
    let key = PKey::from_rsa(Rsa::public_key_from_pem_pkcs1(public_key)?)?;
    let mut verifier = PkeyCtx::new(&key)?;
    verifier.verify_recover_init()?;
    verifier.set_rsa_padding(Padding::NONE)?;
    let mut message = [0; BLOCK];
    let mut directory = Vec::with_capacity(blocks.len() * PAYLOAD);
    for (block, signature) in blocks.iter().enumerate() {
        let n = verifier
            .verify_recover(signature, Some(&mut message))
            .map_err(|_| Bhd5Error::InvalidBlock(block))?;
        if n != BLOCK || message[0] != 0 || (block == 0 && &message[1..5] != b"BHD5") {
            return Err(Bhd5Error::InvalidBlock(block));
        }
        directory.extend_from_slice(&message[1..]);
    }
    // The final message can contain zero fill after the declared directory.
    let size = u32::from_le_bytes(directory[12..16].try_into().unwrap()) as usize;
    if size < 0x1c
        || size > directory.len()
        || directory.len() - size >= PAYLOAD
        || directory[size..].iter().any(|&b| b != 0)
    {
        return Err(Bhd5Error::Padding {
            size,
            len: directory.len(),
        });
    }
    directory.truncate(size);
    Ok(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bhd5::Index;

    #[test]
    fn signed_directory_keeps_leading_zeroes_and_checks_the_last_block() {
        // Independent test key. The fixture contains only a header and a salt.
        let rsa = Rsa::generate(2048).unwrap();
        let public = rsa.public_key_to_pem_pkcs1().unwrap();
        let key = PKey::from_rsa(rsa).unwrap();
        let mut signer = PkeyCtx::new(&key).unwrap();
        signer.sign_init().unwrap();
        signer.set_rsa_padding(Padding::NONE).unwrap();
        let mut directory = [0u8; 2 * PAYLOAD];
        directory[..5].copy_from_slice(b"BHD5\xff");
        directory[8] = 1;
        let size = PAYLOAD + 6;
        directory[12..16].copy_from_slice(&(size as u32).to_le_bytes());
        directory[20..24].copy_from_slice(&(size as u32).to_le_bytes());
        directory[24..28].copy_from_slice(&((size - 28) as u32).to_le_bytes());
        directory[PAYLOAD - 1] = 0x91;
        directory[size - 1] = 0x37;
        let mut sign = |data: &[u8]| {
            let mut input = Vec::new();
            for chunk in data.as_chunks::<PAYLOAD>().0 {
                let mut message = [0u8; BLOCK];
                message[1..].copy_from_slice(chunk);
                signer.sign_to_vec(&message, &mut input).unwrap();
            }
            input
        };
        let input = sign(&directory);
        let bytes = recover(&input, &public).unwrap();
        assert_eq!(bytes, directory[..size]);
        assert_eq!(Index::parse(&bytes).unwrap().to_bytes().unwrap(), bytes);
        assert!(matches!(
            recover(&input[..BLOCK], &public),
            Err(Bhd5Error::Padding { .. })
        ));
        let mut corrupt = input;
        corrupt[BLOCK..].fill(0xff);
        assert!(matches!(
            recover(&corrupt, &public),
            Err(Bhd5Error::InvalidBlock(1))
        ));
        directory[size] = 1;
        assert!(matches!(
            recover(&sign(&directory), &public),
            Err(Bhd5Error::Padding { .. })
        ));
    }
}
