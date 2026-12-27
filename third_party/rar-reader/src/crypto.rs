// The key derivation of RAR 3 and 4 and that of RAR 5 with its keyed checksums are ported from rardecode
// (archive15.go, archive50.go, reader.go) and checked against RARLAB's public note on RAR 5; what RAR 3 does to long
// passwords is ported from rarfile (Rar3Sha1).
//
// Copyright (c) 2015, Nicholas Waples. All rights reserved. 2-clause BSD license, see LICENSE.
// Copyright (c) 2005-2024 Marko Kreen <markokr@gmail.com>. ISC license, see LICENSE.

//! Passwords: AES-128 for RAR 3 and 4, AES-256 for RAR 5.

use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
use aes::{Aes128Dec, Aes256Dec};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, Result};

const BLOCK: usize = 16;
/// Longer passwords are cut off.
const MAX_PASSWORD: usize = 127;
/// The logarithm of the number of rounds: more would take minutes.
const MAX_ROUNDS: u8 = 24;
/// Files of one archive usually share their salt, but need not.
const MAX_CACHED: usize = 16;

/// How something is encrypted, as its header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Encryption {
    Rar4 {
        salt: Vec<u8>,
    },
    Rar5 {
        rounds: u8,
        salt: [u8; 16],
        iv: [u8; 16],
        /// Tells a wrong password from a right one.
        check: Option<[u8; 8]>,
        /// The checksums depend on the key.
        keyed_checksum: bool,
    },
}

#[derive(Clone)]
struct Keys {
    encryption: Encryption,
    key: Zeroizing<[u8; 32]>,
    iv: [u8; 16],
    checksum_key: Zeroizing<[u8; 32]>,
    check: [u8; 8],
}

/// A password with the keys made from it. Overwritten when it is dropped.
pub(crate) struct Password {
    text: Zeroizing<String>,
    cache: Vec<Keys>,
}

impl Password {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: Zeroizing::new(text.chars().take(MAX_PASSWORD).collect()),
            cache: Vec::new(),
        }
    }

    fn keys(&mut self, encryption: &Encryption) -> Result<&Keys> {
        let same = |k: &Keys| match (&k.encryption, encryption) {
            // One key serves files with several start vectors.
            (
                Encryption::Rar5 {
                    rounds: a, salt: b, ..
                },
                Encryption::Rar5 { rounds, salt, .. },
            ) => a == rounds && b == salt,
            (a, b) => a == b,
        };
        let at = match self.cache.iter().position(same) {
            Some(at) => at,
            None => {
                let keys = match encryption {
                    Encryption::Rar4 { salt } => rar4_keys(&self.text, salt, encryption),
                    Encryption::Rar5 { rounds, salt, .. } => {
                        if *rounds > MAX_ROUNDS {
                            return Err(Error::Corrupt("too many rounds of key derivation"));
                        }
                        rar5_keys(&self.text, *rounds, salt, encryption)
                    }
                };
                if self.cache.len() == MAX_CACHED {
                    self.cache.remove(0);
                }
                self.cache.push(keys);
                self.cache.len() - 1
            }
        };
        let keys = &self.cache[at];
        if let Encryption::Rar5 {
            check: Some(check), ..
        } = encryption
        {
            if *check != keys.check {
                return Err(Error::WrongPassword);
            }
        }
        Ok(keys)
    }

    /// What decrypts something from its start.
    pub(crate) fn cipher(&mut self, encryption: &Encryption) -> Result<Cipher> {
        let keys = self.keys(encryption)?;
        Ok(match encryption {
            Encryption::Rar4 { .. } => Cipher {
                aes: Aes::Rar4(Aes128Dec::new(&Array(first(&keys.key[..])))),
                last: keys.iv,
            },
            Encryption::Rar5 { iv, .. } => Cipher {
                aes: Aes::Rar5(Aes256Dec::new(&Array(*keys.key))),
                last: *iv,
            },
        })
    }

    /// The key that checksums of this file are made with, if they are.
    pub(crate) fn checksum_key(
        &mut self,
        encryption: &Encryption,
    ) -> Result<Option<Zeroizing<[u8; 32]>>> {
        match encryption {
            Encryption::Rar5 {
                keyed_checksum: true,
                ..
            } => Ok(Some(self.keys(encryption)?.checksum_key.clone())),
            _ => Ok(None),
        }
    }
}

fn first<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&bytes[..N]);
    out
}

fn rar4_keys(password: &str, salt: &[u8], encryption: &Encryption) -> Keys {
    const ROUNDS: u32 = 0x40000;
    let mut seed: Zeroizing<Vec<u8>> =
        Zeroizing::new(password.encode_utf16().flat_map(u16::to_le_bytes).collect());
    seed.extend_from_slice(salt);
    let mut hash = Sha1::new();
    let mut fed = 0;
    let mut iv = [0; BLOCK];
    for round in 0..ROUNDS {
        hash.update(seed.as_slice());
        spoil(&mut seed, fed % 64);
        hash.update(&round.to_le_bytes()[..3]);
        fed += seed.len() + 3;
        if round % (ROUNDS / 16) == 0 {
            iv[(round / (ROUNDS / 16)) as usize] = hash.clone().finalize()[19];
        }
    }
    let digest = hash.finalize();
    let mut key = Zeroizing::new([0; 32]);
    let words = digest.as_chunks::<4>().0.iter();
    for (to, from) in key.as_chunks_mut::<4>().0.iter_mut().zip(words.take(4)) {
        *to = *from;
        to.reverse();
    }
    Keys {
        encryption: encryption.clone(),
        key,
        iv,
        checksum_key: Zeroizing::default(),
        check: [0; 8],
    }
}

/// RAR's SHA-1 overwrote what it was given, except what passed through its buffer: every whole block after the first
/// boundary. With a long password that changes the rounds that follow.
fn spoil(data: &mut [u8], buffered: usize) {
    if data.len() <= 64 {
        return;
    }
    for block in data[64 - buffered..].as_chunks_mut::<64>().0 {
        let mut words = [0u32; 16];
        for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for t in 16..80 {
            let mixed =
                words[(t - 3) & 15] ^ words[(t - 8) & 15] ^ words[(t - 14) & 15] ^ words[t & 15];
            words[t & 15] = mixed.rotate_left(1);
        }
        for (word, bytes) in words.iter().zip(block.as_chunks_mut().0) {
            *bytes = word.to_le_bytes();
        }
        words.zeroize();
    }
}

/// HMAC with SHA-256.
fn mac(key: &[u8]) -> Hmac<Sha256> {
    // Only fails for keys of a fixed length, which these are not.
    <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes keys of every length")
}

/// PBKDF2 with three results: after the rounds the key, 16 rounds later that of the checksums, and after 16 more the check.
fn rar5_keys(password: &str, rounds: u8, salt: &[u8; 16], encryption: &Encryption) -> Keys {
    let prf = mac(password.as_bytes());
    let mut last: Zeroizing<[u8; 32]> = Zeroizing::new(
        prf.clone()
            .chain_update(salt)
            .chain_update([0, 0, 0, 1])
            .finalize()
            .into_bytes()
            .into(),
    );
    let mut sum = last.clone();
    let mut results: [Zeroizing<[u8; 32]>; 3] = Default::default();
    for (result, count) in results.iter_mut().zip([(1u32 << rounds) - 1, 16, 16]) {
        for _ in 0..count {
            *last = prf
                .clone()
                .chain_update(last.as_slice())
                .finalize()
                .into_bytes()
                .into();
            sum.iter_mut().zip(last.iter()).for_each(|(s, l)| *s ^= l);
        }
        *result = sum.clone();
    }
    let [key, checksum_key, folded] = results;
    let mut check = [0; 8];
    folded
        .iter()
        .enumerate()
        .for_each(|(i, byte)| check[i % 8] ^= byte);
    Keys {
        encryption: encryption.clone(),
        key,
        iv: [0; 16],
        checksum_key,
        check,
    }
}

/// The value that tells a wrong password, unless it is damaged itself.
pub(crate) fn password_check(stored: &[u8; 12]) -> Option<[u8; 8]> {
    let (check, sum) = stored.split_at(8);
    (Sha256::digest(check)[..4] == *sum).then(|| first(check))
}

/// A CRC-32 as it is stored when it depends on the key.
pub(crate) fn keyed_crc(crc: u32, key: &[u8; 32]) -> u32 {
    let keyed = mac(key)
        .chain_update(crc.to_le_bytes())
        .finalize()
        .into_bytes();
    keyed
        .as_chunks()
        .0
        .iter()
        .fold(0, |sum, word| sum ^ u32::from_le_bytes(*word))
}

pub(crate) fn keyed_hash(hash: &[u8; 32], key: &[u8; 32]) -> [u8; 32] {
    mac(key).chain_update(hash).finalize().into_bytes().into()
}

enum Aes {
    Rar4(Aes128Dec),
    Rar5(Aes256Dec),
}

/// Decrypts a stream of blocks, each chained to the one before.
pub(crate) struct Cipher {
    aes: Aes,
    last: [u8; BLOCK],
}

impl Cipher {
    /// `data` holds whole blocks; what is left over at its end stays as it is.
    pub(crate) fn decrypt(&mut self, data: &mut [u8]) {
        for block in data.as_chunks_mut::<BLOCK>().0 {
            let encrypted = Array(*block);
            let mut plain = encrypted;
            match &self.aes {
                Aes::Rar4(aes) => aes.decrypt_block(&mut plain),
                Aes::Rar5(aes) => aes.decrypt_block(&mut plain),
            }
            for i in 0..BLOCK {
                block[i] = plain[i] ^ self.last[i];
            }
            self.last = encrypted.0;
        }
    }
}

/// The next multiple of the size of a block.
pub(crate) fn whole_blocks(size: u64) -> u64 {
    size.next_multiple_of(BLOCK as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The results are those of rarfile.
    #[test]
    fn keys_of_rar_4_also_for_long_passwords() {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let salt = b"saltsalt".to_vec();
        let encryption = Encryption::Rar4 { salt: salt.clone() };
        for (password, key, iv) in [
            (
                "password".to_owned(),
                "bbb0a0dfb60627d4e05771fcaffb310a",
                "3ee9353d6a61f808ea4d0123b41affbf",
            ),
            (
                "a password of more than twenty-eight signs".to_owned(),
                "9c1d97a93b81bfe06e8471907ed22f76",
                "7ad2bf62a22b6f9d3391c6de7ed26c1c",
            ),
            (
                "p".repeat(127),
                "3f505a8781f6e13225d27c8df4b4009c",
                "59e4740a3ed3935ca069e936e7122e1a",
            ),
        ] {
            let keys = rar4_keys(&password, &salt, &encryption);
            assert_eq!(hex(&keys.key[..16]), key);
            assert_eq!(hex(&keys.iv), iv);
        }
    }

    #[test]
    fn a_damaged_check_is_no_wrong_password() {
        let mut stored = [7; 12];
        assert_eq!(password_check(&stored), None);
        let sum = Sha256::digest([7; 8]);
        stored[8..].copy_from_slice(&sum[..4]);
        assert_eq!(password_check(&stored), Some([7; 8]));
    }
}
