//! Is this program file signed by Microsoft, and what does the signature call it?
//!
//! The signature is checked as Windows does it: the file has the digest that was signed, the signer's certificate has the key
//! that signed it, and the certificates lead up to one of Microsoft's own. Expired certificates count: old installers
//! stay what they are.

use crate::{
    der::{self, Der, Element},
    pe::Image,
};
use oc_model::{
    Result,
    bytes::{u16_at, u32_at},
};
use ring::{
    digest::{self, Digest},
    signature::{
        self, RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY, RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_2048_8192_SHA384,
        RsaParameters, UnparsedPublicKey,
    },
};
use std::ops::Range;

/// From https://www.microsoft.com/pki/certs/
const ROOTS: [&[u8]; 4] = [
    include_bytes!("../data/microsoft-root-1997.cer"),
    include_bytes!("../data/microsoft-root-2001.cer"),
    include_bytes!("../data/microsoft-root-2010.cer"),
    include_bytes!("../data/microsoft-root-2011.cer"),
];
/// Signs what `samples::sign_as_microsoft` makes. A released app does not know it.
#[cfg(debug_assertions)]
const TEST_ROOT: Option<&[u8]> = Some(include_bytes!("../data/test/root.cer"));
#[cfg(not(debug_assertions))]
const TEST_ROOT: Option<&[u8]> = None;

const MICROSOFT: &[u8] = b"Microsoft Corporation";
/// Real ones have at most 20 KB.
const LARGEST: u32 = 1 << 20;
const MOST_CERTIFICATES: usize = 32;
/// From the signer up to the root.
const LONGEST_CHAIN: usize = 5;
const PIECE: usize = 1 << 20;

// Names of things, as DER writes them.
pub(crate) const SIGNED_DATA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x07\x02";
pub(crate) const PROGRAM_DIGEST: &[u8] = b"\x2b\x06\x01\x04\x01\x82\x37\x02\x01\x04";
pub(crate) const PROGRAM_NAME: &[u8] = b"\x2b\x06\x01\x04\x01\x82\x37\x02\x01\x0c";
pub(crate) const MESSAGE_DIGEST: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x09\x04";
const ORGANISATION: &[u8] = b"\x55\x04\x0a";
const FOR_CODE: &[u8] = b"\x06\x08\x2b\x06\x01\x05\x05\x07\x03\x03";
const SHA1: &[u8] = b"\x2b\x0e\x03\x02\x1a";
pub(crate) const SHA256: &[u8] = b"\x60\x86\x48\x01\x65\x03\x04\x02\x01";
const SHA384: &[u8] = b"\x60\x86\x48\x01\x65\x03\x04\x02\x02";
const SHA1_WITH_RSA: [&[u8]; 2] = [b"\x2a\x86\x48\x86\xf7\x0d\x01\x01\x05", b"\x2b\x0e\x03\x02\x1d"];
const SHA256_WITH_RSA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01\x0b";
const SHA384_WITH_RSA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01\x0c";

/// A signature that Microsoft made. Whether it was made for this very file, only [`Signed::is_for`] tells: that reads all of it.
pub(crate) struct Signed {
    /// What the makers called the file when they signed it. May be empty.
    pub program_name: String,
    hash: &'static digest::Algorithm,
    digest: Vec<u8>,
}

/// None for a file without a signature, with a damaged one and with one of anybody else.
pub(crate) fn by_microsoft(image: &Image) -> Result<Option<Signed>> {
    let place = image.certificates();
    let size = (place.end - place.start).min(LARGEST.into()) as usize;
    let table = image.source.read(place.start, size)?;
    // Length, version 2, and the kind that programs have.
    let is_known = u16_at(&table, 4) == Some(0x0200) && u16_at(&table, 6) == Some(2);
    let len = u32_at(&table, 0).unwrap_or(0) as usize;
    Ok(table.get(8..len).filter(|_| is_known).and_then(read))
}

impl Signed {
    pub fn is_for(&self, image: &Image) -> Result<bool> {
        Ok(hash_of(image, self.hash)?.is_some_and(|digest| digest.as_ref() == self.digest))
    }
}

/// The digest leaves out what signing changes: the checksum, the place of the signature and the signature. None when something
/// follows the signature.
fn hash_of(image: &Image, hash: &'static digest::Algorithm) -> Result<Option<Digest>> {
    let certificates = image.certificates();
    if certificates.end != image.source.len() {
        return Ok(None);
    }
    let [checksum, place] = image.changed_by_signing();
    let parts: [Range<u64>; 3] = [
        0..checksum.start,
        checksum.end..place.start,
        place.end..certificates.start,
    ];
    let mut context = digest::Context::new(hash);
    for mut part in parts {
        while part.start < part.end {
            let piece = image
                .source
                .read(part.start, PIECE.min((part.end - part.start) as usize))?;
            if piece.is_empty() {
                return Ok(None);
            }
            context.update(&piece);
            part.start += piece.len() as u64;
        }
    }
    Ok(Some(context.finish()))
}

fn read(message: &[u8]) -> Option<Signed> {
    let mut message = Der(message).need(der::SEQUENCE)?.inside();
    (message.need(der::NAME)?.body == SIGNED_DATA).then_some(())?;
    let mut signed = message.need(0xa0)?.inside().need(der::SEQUENCE)?.inside();
    signed.need(der::INTEGER)?;
    signed.need(der::SET)?;
    let mut content = signed.need(der::SEQUENCE)?.inside();
    (content.need(der::NAME)?.body == PROGRAM_DIGEST).then_some(())?;
    let content = content.need(0xa0)?.inside().need(der::SEQUENCE)?;
    let certificates: Vec<Certificate> = signed
        .need(0xa0)?
        .inside()
        .take(MOST_CERTIFICATES)
        .filter_map(certificate)
        .collect();
    signed.need_if(0xa1);
    let mut signer = signed.need(der::SET)?.inside().need(der::SEQUENCE)?.inside();

    signer.need(der::INTEGER)?;
    let mut who = signer.need(der::SEQUENCE)?.inside();
    let (issuer, number) = (who.need(der::SEQUENCE)?.whole, who.need(der::INTEGER)?.body);
    let (hash, algorithm) = hash_named(signer.need(der::SEQUENCE)?)?;
    let attributes = signer.need(0xa0)?;
    signer.need(der::SEQUENCE)?;
    let signature = signer.need(der::BYTES)?.body;

    // Attributes: the digest of the content is one of them, and the signature is over them, written as a set.
    let digest = attribute(attributes, MESSAGE_DIGEST)?.inside().need(der::BYTES)?.body;
    (digest::digest(hash, content.body).as_ref() == digest).then_some(())?;
    let mut text = attributes.whole.to_vec();
    text[0] = der::SET;
    let certificate = certificates.iter().find(|c| c.issuer == issuer && c.number == number)?;
    UnparsedPublicKey::new(algorithm, certificate.key)
        .verify(&text, signature)
        .ok()?;
    (certificate.is_microsofts() && leads_to_microsoft(certificate, &certificates)).then_some(())?;

    let mut content = content.inside();
    content.need(der::SEQUENCE)?;
    let mut wanted = content.need(der::SEQUENCE)?.inside();
    let (hash, _) = hash_named(wanted.need(der::SEQUENCE)?)?;
    Some(Signed {
        program_name: program_name(attributes).unwrap_or_default(),
        hash,
        digest: wanted.need(der::BYTES)?.body.to_vec(),
    })
}

/// The first value of the attribute with this name, as a set.
fn attribute<'a>(attributes: Element<'a>, name: &[u8]) -> Option<Element<'a>> {
    attributes.inside().find_map(|attribute| {
        let mut parts = attribute.inside();
        (parts.need(der::NAME)?.body == name).then(|| parts.need(der::SET))?
    })
}

fn program_name(attributes: Element) -> Option<String> {
    let name = attribute(attributes, PROGRAM_NAME)?;
    let name = name
        .inside()
        .need(der::SEQUENCE)?
        .inside()
        .need(0xa0)?
        .inside()
        .next()?;
    Some(match name.tag {
        0x80 => {
            let units = name.body.as_chunks::<2>().0.iter().map(|u| u16::from_be_bytes(*u));
            char::decode_utf16(units).map(|c| c.unwrap_or(' ')).collect()
        }
        _ => String::from_utf8_lossy(name.body).into_owned(),
    })
}

fn hash_named(algorithm: Element) -> Option<(&'static digest::Algorithm, &'static RsaParameters)> {
    Some(match algorithm.inside().need(der::NAME)?.body {
        SHA1 => (
            &digest::SHA1_FOR_LEGACY_USE_ONLY,
            &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
        ),
        SHA256 => (&digest::SHA256, &RSA_PKCS1_2048_8192_SHA256),
        SHA384 => (&digest::SHA384, &RSA_PKCS1_2048_8192_SHA384),
        _ => return None,
    })
}

struct Certificate<'a> {
    /// What its issuer signed.
    text: &'a [u8],
    number: &'a [u8],
    issuer: &'a [u8],
    subject: &'a [u8],
    key: &'a [u8],
    algorithm: &'a [u8],
    signature: &'a [u8],
}

fn certificate(element: Element<'_>) -> Option<Certificate<'_>> {
    let mut parts = element.inside();
    let text = parts.need(der::SEQUENCE)?;
    let algorithm = parts.need(der::SEQUENCE)?.inside().need(der::NAME)?.body;
    let signature = bits(parts.need(der::BITS)?)?;
    let mut fields = text.inside();
    fields.need_if(0xa0);
    let number = fields.need(der::INTEGER)?.body;
    fields.need(der::SEQUENCE)?;
    let issuer = fields.need(der::SEQUENCE)?.whole;
    fields.need(der::SEQUENCE)?;
    let subject = fields.need(der::SEQUENCE)?.whole;
    let mut key = fields.need(der::SEQUENCE)?.inside();
    key.need(der::SEQUENCE)?;
    Some(Certificate {
        text: text.whole,
        number,
        issuer,
        subject,
        key: bits(key.need(der::BITS)?)?,
        algorithm,
        signature,
    })
}

/// Whole bytes: the first says how many bits at the end do not count.
fn bits(element: Element<'_>) -> Option<&[u8]> {
    element.body.strip_prefix(&[0])
}

impl Certificate<'_> {
    /// Made for Microsoft itself, to sign programs with.
    fn is_microsofts(&self) -> bool {
        let is_theirs = |part: Element| {
            let mut pair = part
                .inside()
                .need(der::SEQUENCE)
                .into_iter()
                .flat_map(|pair| pair.inside());
            pair.next().is_some_and(|name| name.body == ORGANISATION)
                && pair.next().is_some_and(|value| value.body == MICROSOFT)
        };
        let subject = Der(self.subject).next();
        subject.into_iter().flat_map(|s| s.inside()).any(is_theirs)
            && self.text.windows(FOR_CODE.len()).any(|part| part == FOR_CODE)
    }

    fn is_signed_by(&self, key: &[u8]) -> bool {
        let algorithm: &dyn signature::VerificationAlgorithm = match self.algorithm {
            SHA256_WITH_RSA => &RSA_PKCS1_2048_8192_SHA256,
            SHA384_WITH_RSA => &RSA_PKCS1_2048_8192_SHA384,
            old if SHA1_WITH_RSA.contains(&old) => &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
            _ => return false,
        };
        UnparsedPublicKey::new(algorithm, key)
            .verify(self.text, self.signature)
            .is_ok()
    }
}

fn leads_to_microsoft(certificate: &Certificate, others: &[Certificate]) -> bool {
    let roots: Vec<Certificate> = ROOTS
        .into_iter()
        .chain(TEST_ROOT)
        .filter_map(|root| self::certificate(Der(root).next()?))
        .collect();
    let mut current = certificate;
    for _ in 0..LONGEST_CHAIN {
        let issues = |c: &&Certificate| c.subject == current.issuer && current.is_signed_by(c.key);
        if roots.iter().any(|root| issues(&root)) {
            return true;
        }
        let Some(next) = others.iter().find(issues) else {
            return false;
        };
        current = next;
    }
    false
}
