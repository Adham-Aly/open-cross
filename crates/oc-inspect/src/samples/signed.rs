//! Signatures like Microsoft's, by a test key that only debug builds trust.

use crate::{
    der::{self, Der},
    signature::{MESSAGE_DIGEST, PROGRAM_DIGEST, PROGRAM_NAME, SHA256, SIGNED_DATA},
};
use oc_model::bytes::{u16_at, u32_at};
use ring::{
    digest,
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};

const CERTIFICATE: &[u8] = include_bytes!("../../data/test/signer.cer");
/// A private key made only for tests, and public on purpose: it protects nothing, and a released app does not trust it.
const KEY: &[u8] = include_bytes!("../../data/test/signer.pk8");
const RSA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01";
const PROGRAM_IMAGE: &[u8] = b"\x2b\x06\x01\x04\x01\x82\x37\x02\x01\x0f";

/// Signs a program file without a signature. `program_name` is what the signature calls it, and may be empty. What the program
/// is to have behind its end has to be there before.
pub fn sign_as_microsoft(program: &[u8], program_name: &str) -> Vec<u8> {
    let mut file = program.to_vec();
    super::pad(&mut file, 8);
    let optional = u32_at(&file, 0x3c).expect("a program file") as usize + 24;
    let list = optional
        + if u16_at(&file, optional) == Some(0x20b) {
            112
        } else {
            96
        };
    let (checksum, entry) = (optional + 64, list + 4 * 8);
    let without = [&file[..checksum], &file[checksum + 4..entry], &file[entry + 8..]].concat();
    let message = message(digest::digest(&digest::SHA256, &without).as_ref(), program_name);

    let mut table = Vec::new();
    let size = (8 + message.len()).next_multiple_of(8);
    super::put32(&mut table, &[size as u32]);
    super::put16(&mut table, &[0x0200, 2]);
    table.extend(message);
    super::pad(&mut table, 8);
    let place = file.len() as u32;
    file[entry..entry + 4].copy_from_slice(&place.to_le_bytes());
    file[entry + 4..entry + 8].copy_from_slice(&(size as u32).to_le_bytes());
    file.extend(table);
    file
}

fn message(file_digest: &[u8], program_name: &str) -> Vec<u8> {
    let sha256 = element(der::SEQUENCE, &[&named(SHA256), &[5, 0]]);
    let content = [
        element(der::SEQUENCE, &[&named(PROGRAM_IMAGE)]),
        element(der::SEQUENCE, &[&sha256, &element(der::BYTES, &[file_digest])]),
    ]
    .concat();
    let name: Vec<u8> = program_name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let name = element(der::SEQUENCE, &[&element(0xa0, &[&element(0x80, &[&name])])]);
    let digest = element(der::BYTES, &[digest::digest(&digest::SHA256, &content).as_ref()]);
    let attribute = |id, value: &[u8]| element(der::SEQUENCE, &[&named(id), &element(der::SET, &[value])]);
    let attributes = [attribute(PROGRAM_NAME, &name), attribute(MESSAGE_DIGEST, &digest)].concat();

    let key = RsaKeyPair::from_pkcs8(KEY).expect("the test key");
    let mut signature = vec![0; key.public().modulus_len()];
    let signed = element(der::SET, &[&attributes]);
    key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), &signed, &mut signature)
        .expect("the test key signs");

    let one = [der::INTEGER, 1, 1];
    let signer = element(
        der::SEQUENCE,
        &[
            &one,
            &issuer_and_number(),
            &sha256,
            &element(0xa0, &[&attributes]),
            &element(der::SEQUENCE, &[&named(RSA), &[5, 0]]),
            &element(der::BYTES, &[&signature]),
        ],
    );
    let data = element(
        der::SEQUENCE,
        &[
            &one,
            &element(der::SET, &[&sha256]),
            &element(
                der::SEQUENCE,
                &[
                    &named(PROGRAM_DIGEST),
                    &element(0xa0, &[&element(der::SEQUENCE, &[&content])]),
                ],
            ),
            &element(0xa0, &[CERTIFICATE]),
            &element(der::SET, &[&signer]),
        ],
    );
    element(der::SEQUENCE, &[&named(SIGNED_DATA), &element(0xa0, &[&data])])
}

fn issuer_and_number() -> Vec<u8> {
    let text = Der(CERTIFICATE)
        .next()
        .and_then(|c| c.inside().next())
        .expect("a certificate");
    let fields: Vec<&[u8]> = text.inside().map(|field| field.whole).collect();
    element(der::SEQUENCE, &[fields[3], fields[1]])
}

fn named(id: &[u8]) -> Vec<u8> {
    element(der::NAME, &[id])
}

fn element(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut element = vec![tag];
    match body.len() {
        short @ 0..0x80 => element.push(short as u8),
        long => element.extend([&[0x82][..], &(long as u16).to_be_bytes()].concat()),
    }
    element.extend(body);
    element
}
