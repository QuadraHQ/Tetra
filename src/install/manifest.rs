use anyhow::{Context, Result, ensure};

const XML: usize = 0x0003;
const STRING_POOL: usize = 0x0001;
const RESOURCE_MAP: usize = 0x0180;
const START_ELEMENT: usize = 0x0102;
const UTF8_POOL: usize = 1 << 8;
const VERSION_CODE_RESOURCE: usize = 0x0101_021b;
const ATTRIBUTE_SIZE: usize = 20;
const DAMAGED: &str = "the APK's manifest is damaged";

#[derive(Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version_code: u64,
    pub is_split: bool,
}

fn number<const SIZE: usize>(bytes: &[u8], at: usize) -> Result<usize> {
    let bytes = bytes.get(at..at + SIZE).context(DAMAGED)?;
    Ok(bytes.iter().rev().fold(0, |value, byte| value << 8 | *byte as usize))
}

fn pool_string(pool: &[u8], index: usize) -> Result<String> {
    ensure!(index < number::<4>(pool, 8)?, DAMAGED);
    let at = number::<4>(pool, 20)? + number::<4>(pool, 28 + index * 4)?;
    let text = pool.get(at..).context(DAMAGED)?;
    if number::<4>(pool, 16)? & UTF8_POOL != 0 {
        let skip = |at: usize| Ok::<_, anyhow::Error>(if number::<1>(text, at)? & 0x80 != 0 { 2 } else { 1 });
        let bytes_at = skip(0)?;
        let start = bytes_at + skip(bytes_at)?;
        let length = if start - bytes_at == 2 { (number::<1>(text, bytes_at)? & 0x7f) << 8 | number::<1>(text, bytes_at + 1)? } else { number::<1>(text, bytes_at)? };
        return Ok(String::from_utf8_lossy(text.get(start..start + length).context(DAMAGED)?).into_owned());
    }
    let length = number::<2>(text, 0)?;
    let units: Vec<u16> = text.get(2..2 + length * 2).context(DAMAGED)?.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    Ok(String::from_utf16_lossy(&units))
}

pub fn parse(xml: &[u8]) -> Result<Package> {
    ensure!(number::<2>(xml, 0)? == XML, DAMAGED);
    let (mut pool, mut resources): (&[u8], &[u8]) = (&[], &[]);
    let mut at = number::<2>(xml, 2)?;
    loop {
        let size = number::<4>(xml, at + 4)?;
        let chunk = xml.get(at..at + size).filter(|chunk| chunk.len() >= 8).context(DAMAGED)?;
        match number::<2>(chunk, 0)? {
            STRING_POOL => pool = chunk,
            RESOURCE_MAP => resources = &chunk[8..],
            START_ELEMENT => return root_element(chunk, pool, resources),
            _ => {}
        }
        at += size;
    }
}

fn root_element(element: &[u8], pool: &[u8], resources: &[u8]) -> Result<Package> {
    let body = number::<2>(element, 2)?;
    ensure!(pool_string(pool, number::<4>(element, body + 4)?)? == "manifest", DAMAGED);
    let first = body + number::<2>(element, body + 8)?;
    let (mut name, mut version_code, mut is_split) = (None, None, false);
    for index in 0..number::<2>(element, body + 12)? {
        let attribute = first + index * ATTRIBUTE_SIZE;
        let key = number::<4>(element, attribute + 4)?;
        let value = number::<4>(element, attribute + 16)?;
        if number::<4>(resources, key * 4).ok() == Some(VERSION_CODE_RESOURCE) {
            version_code = Some(value as u64);
            continue;
        }
        match pool_string(pool, key)?.as_str() {
            "package" => name = Some(pool_string(pool, value)?),
            "split" => is_split = true,
            _ => {}
        }
    }
    Ok(Package { name: name.context(DAMAGED)?, version_code: version_code.context(DAMAGED)?, is_split })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: u16, header: &[u8], body: &[u8]) -> Vec<u8> {
        let mut bytes = kind.to_le_bytes().to_vec();
        bytes.extend((8 + header.len() as u16).to_le_bytes());
        bytes.extend((8 + (header.len() + body.len()) as u32).to_le_bytes());
        bytes.extend(header);
        bytes.extend(body);
        bytes
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    fn encode(package: &str, version_code: u32, split: bool) -> Vec<u8> {
        let strings = ["versionCode", "manifest", "package", "split", package];
        let (mut offsets, mut text) = (Vec::new(), Vec::new());
        for string in strings {
            offsets.push(text.len() as u32);
            text.extend((string.len() as u16).to_le_bytes());
            text.extend(string.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        let header = words(&[strings.len() as u32, 0, 0, 28 + 4 * strings.len() as u32, 0]);
        let pool = chunk(STRING_POOL as u16, &header, &[words(&offsets), text].concat());
        let resources = chunk(RESOURCE_MAP as u16, &[], &words(&[VERSION_CODE_RESOURCE as u32]));
        let mut attributes = vec![[u32::MAX, 0, u32::MAX, 0x1000_0008, version_code], [u32::MAX, 2, 4, 0x0300_0008, 4]];
        if split {
            attributes.push([u32::MAX, 3, 4, 0x0300_0008, 4]);
        }
        let mut element = words(&[u32::MAX, 1, 20 | 20 << 16, attributes.len() as u32, 0]);
        element.extend(words(&attributes.concat()));
        let element = chunk(START_ELEMENT as u16, &words(&[1, u32::MAX]), &element);
        chunk(XML as u16, &[], &[pool, resources, element].concat())
    }

    #[test]
    fn reads_the_package_version_and_split() {
        let base = parse(&encode("com.roblox.client", 25104, false)).unwrap();
        assert_eq!(base, Package { name: "com.roblox.client".into(), version_code: 25104, is_split: false });
        assert!(parse(&encode("com.roblox.client", 25104, true)).unwrap().is_split);
    }

    #[test]
    fn a_damaged_manifest_is_an_error() {
        let whole = encode("com.roblox.client", 25104, false);
        for length in 0..whole.len() {
            assert!(parse(&whole[..length]).is_err(), "length {length}");
        }
    }
}
