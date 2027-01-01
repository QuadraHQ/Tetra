use anyhow::{Context, Result, bail, ensure};
use ring::signature::{RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY as RSA_PKCS1_ROBLOX_KEY_SIZE, UnparsedPublicKey};
use sha2::{Digest, Sha256};

const PHONE_CERTIFICATE_SHA256: &str = "44932ea35a17a267372d71b54d1a0cb3da0dca5113e94406ae2fe18090ba1477";
const QUEST_CERTIFICATE_SHA256: &str = "6d13fc84f1fe9d7c94ba5b438b880c60a37788f4ceb4bd52b1222dadd7d26bba";

const END_OF_CENTRAL_DIRECTORY: &[u8] = b"PK\x05\x06";
const END_RECORD_SIZE: usize = 22;
const CENTRAL_DIRECTORY_OFFSET: usize = 16;
const SIGNING_BLOCK_MAGIC: &[u8] = b"APK Sig Block 42";
const SIGNING_BLOCK_FOOTER: usize = 24;
const SCHEME_V2: u32 = 0x7109_871a;
const SCHEME_V3: u32 = 0xf053_68c0;
const RSA_PKCS1_SHA256: u32 = 0x0103;
const CHUNK: usize = 1 << 20;

const DER_SEQUENCE: u8 = 0x30;
const DER_BIT_STRING: u8 = 0x03;
const DER_VERSION: u8 = 0xa0;
const FIELDS_BEFORE_PUBLIC_KEY: usize = 5;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length).context("the signature is cut short")?;
        self.0 = rest;
        Ok(taken)
    }

    fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn prefixed(&mut self) -> Result<Reader<'a>> {
        let length = self.number()? as usize;
        Ok(Reader(self.take(length)?))
    }

    fn der(&mut self) -> Result<(u8, Reader<'a>)> {
        let [tag, first] = *self.take(2)? else { bail!("the certificate is cut short") };
        let length = match first {
            0..=0x7f => first as usize,
            0x81..=0x84 => self.take(first as usize - 0x80)?.iter().fold(0, |length, byte| length << 8 | *byte as usize),
            _ => bail!("the certificate has an unsupported length"),
        };
        Ok((tag, Reader(self.take(length)?)))
    }

    fn der_expecting(&mut self, wanted: u8) -> Result<Reader<'a>> {
        let (tag, content) = self.der()?;
        ensure!(tag == wanted, "the certificate has an unexpected layout");
        Ok(content)
    }
}

struct Sections<'a> {
    entries: &'a [u8],
    signing_block: &'a [u8],
    central_directory: &'a [u8],
    end_record: &'a [u8],
}

fn number_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn sections(apk: &[u8]) -> Result<Sections<'_>> {
    let end = apk.len().checked_sub(END_RECORD_SIZE).context("the file is too small to be an APK")?;
    ensure!(apk[end..].starts_with(END_OF_CENTRAL_DIRECTORY), "the file is not a complete APK");
    let directory = number_at(apk, end + CENTRAL_DIRECTORY_OFFSET).filter(|&at| at <= end).context("the APK has no file list")?;
    let footer = directory.checked_sub(SIGNING_BLOCK_FOOTER).context("the APK is not signed")?;
    ensure!(apk[footer + 8..directory] == *SIGNING_BLOCK_MAGIC, "the APK is not signed");
    let size = u64::from_le_bytes(apk[footer..footer + 8].try_into()?) as usize;
    let start = size.checked_add(8).and_then(|size| directory.checked_sub(size)).filter(|start| start + 8 <= footer).context("the APK's signature is damaged")?;
    ensure!(apk[start..start + 8] == apk[footer..footer + 8], "the APK's signature is damaged");
    Ok(Sections {
        entries: &apk[..start],
        signing_block: &apk[start + 8..footer],
        central_directory: &apk[directory..end],
        end_record: &apk[end..],
    })
}

fn signer(signing_block: &[u8]) -> Result<(u32, Reader<'_>)> {
    let mut blocks = Reader(signing_block);
    let mut found = None;
    while !blocks.0.is_empty() {
        let length = u64::from_le_bytes(blocks.take(8)?.try_into()?) as usize;
        let mut block = Reader(blocks.take(length)?);
        let scheme = block.number()?;
        if scheme == SCHEME_V2 || (scheme == SCHEME_V3 && found.is_none()) {
            found = Some((scheme, block));
        }
    }
    let (scheme, mut block) = found.context("the APK has no supported signature")?;
    let mut signers = block.prefixed()?;
    let signer = signers.prefixed()?;
    ensure!(block.0.is_empty(), "the APK's signature is damaged");
    ensure!(signers.0.is_empty(), "the APK has more than one signer");
    Ok((scheme, signer))
}

struct PublicKey<'a> {
    encoded: &'a [u8],
    rsa: &'a [u8],
}

fn public_key(certificate: &[u8]) -> Result<PublicKey<'_>> {
    let mut details = Reader(certificate).der_expecting(DER_SEQUENCE)?.der_expecting(DER_SEQUENCE)?;
    if details.0.first() == Some(&DER_VERSION) {
        details.der()?;
    }
    for _ in 0..FIELDS_BEFORE_PUBLIC_KEY {
        details.der()?;
    }
    let from_key = details.0;
    let mut key = details.der_expecting(DER_SEQUENCE)?;
    let encoded = &from_key[..from_key.len() - details.0.len()];
    key.der_expecting(DER_SEQUENCE)?;
    let bits = key.der_expecting(DER_BIT_STRING)?.0;
    Ok(PublicKey { encoded, rsa: bits.strip_prefix(&[0]).context("the certificate's key is damaged")? })
}

fn content_digest(sections: &Sections) -> [u8; 32] {
    let mut end_record = sections.end_record.to_vec();
    end_record[CENTRAL_DIRECTORY_OFFSET..CENTRAL_DIRECTORY_OFFSET + 4].copy_from_slice(&(sections.entries.len() as u32).to_le_bytes());
    let mut digests = Vec::new();
    for chunk in [sections.entries, sections.central_directory, &end_record].into_iter().flat_map(|part| part.chunks(CHUNK)) {
        let digest = Sha256::new().chain_update([0xa5]).chain_update((chunk.len() as u32).to_le_bytes()).chain_update(chunk).finalize();
        digests.extend_from_slice(&digest);
    }
    let count = (digests.len() / 32) as u32;
    Sha256::new().chain_update([0x5a]).chain_update(count.to_le_bytes()).chain_update(digests).finalize().into()
}

fn verify_signed_by(apk: &[u8], trusted_certificates_sha256: &[&str]) -> Result<()> {
    let sections = sections(apk)?;
    let (scheme, mut signer) = signer(sections.signing_block)?;
    let signed = signer.prefixed()?.0;
    if scheme == SCHEME_V3 {
        signer.take(8)?;
    }
    let mut signatures = signer.prefixed()?;

    let mut signed_fields = Reader(signed);
    let mut digests = signed_fields.prefixed()?;
    let certificate = signed_fields.prefixed()?.prefixed()?.0;
    let fingerprint: String = Sha256::digest(certificate).iter().map(|byte| format!("{byte:02x}")).collect();
    ensure!(trusted_certificates_sha256.contains(&fingerprint.as_str()), "the APK is not signed by Roblox");
    let key = public_key(certificate)?;
    ensure!(signer.prefixed()?.0 == key.encoded && signer.0.is_empty(), "the APK's signature names another key");

    let mut verified = false;
    while !verified && !signatures.0.is_empty() {
        let mut signature = signatures.prefixed()?;
        if signature.number()? == RSA_PKCS1_SHA256 {
            let signature = signature.prefixed()?.0;
            UnparsedPublicKey::new(&RSA_PKCS1_ROBLOX_KEY_SIZE, key.rsa).verify(signed, signature).ok().context("the APK's signature is wrong")?;
            verified = true;
        }
    }
    ensure!(verified, "the APK's signature uses an unsupported algorithm");
    while !digests.0.is_empty() {
        let mut digest = digests.prefixed()?;
        if digest.number()? == RSA_PKCS1_SHA256 {
            ensure!(digest.prefixed()?.0 == content_digest(&sections), "the APK was changed after Roblox signed it");
            return Ok(());
        }
    }
    bail!("the APK's signature does not cover its content")
}

pub fn verify_roblox(apk: &[u8]) -> Result<()> {
    verify_signed_by(apk, &[PHONE_CERTIFICATE_SHA256, QUEST_CERTIFICATE_SHA256])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNED: &[u8] = include_bytes!("testdata/signed.apk");
    const SIGNED_BY: &str = include_str!("testdata/certificate.sha256");

    #[test]
    fn an_untouched_apk_from_the_expected_signer_is_accepted() {
        verify_signed_by(SIGNED, &[SIGNED_BY.trim()]).unwrap();
        verify_signed_by(SIGNED, &[PHONE_CERTIFICATE_SHA256, SIGNED_BY.trim()]).unwrap();
    }

    #[test]
    fn another_signer_is_refused() {
        assert!(verify_roblox(SIGNED).unwrap_err().to_string().contains("not signed by Roblox"));
    }

    #[test]
    fn no_changed_or_missing_byte_is_accepted() {
        for at in 0..SIGNED.len() {
            let mut changed = SIGNED.to_vec();
            changed[at] ^= 1;
            assert!(verify_signed_by(&changed, &[SIGNED_BY.trim()]).is_err(), "byte {at}");
            assert!(verify_signed_by(&SIGNED[..at], &[SIGNED_BY.trim()]).is_err(), "length {at}");
        }
    }
}
