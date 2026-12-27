use anyhow::{Context, Result, bail};

use crate::loader::LoadedLibrary;

const STATE_GETTER: &str = "55 48 89 E5 53 50 48 89 FB 48 83 C6 14 BA 38 01 00 00 E8 ?? ?? ?? ?? 48 89 D8 48 83 C4 08 5B 5D C3";
const EYE_INITIALIZER: &str = "55 48 89 E5 41 57 41 56 41 55 41 54 53 48 81 EC A8 00 00 00 48 89 B5 50 FF FF FF 48 8B 05 ?? ?? ?? ?? 48 8B 00 48 89 45 D0 B1 01 88 8F 47 01 00 00 88 8F 94 00 00 00 88 8F 44 01 00 00 48 8D 87 70 01 00 00 48 89 85 40 FF FF FF 48 89 BD 38 FF FF FF 48 8D 87 50 01 00 00";
const MOTOR_INTENSITY_READER: &str = "55 48 89 E5 41 57 41 56 53 48 83 EC 68 4C 8B 35 ?? ?? ?? ?? 49 8B 06 48 89 45 E0 48 8B 07 4C 8B 38 4C 39 78 08 74";
const SET_RENDERING: &str = "55 48 89 E5 41 57 41 56 41 54 53 48 83 EC 20 49 89 D6 48 89 FB 4C 8B 25 ?? ?? ?? ?? 49 8B 04 24 48 89 45 D8 40 88 75 D7 89 4D D0 F3 0F 11 45 CC 40 38 B7 98 01 00 00 75 ?? 48 8B 83 A0 01 00 00 49 3B 06";
const SET_CAPTURE: &str = "55 48 89 E5 41 57 41 56 41 55 41 54 53 48 81 EC ?? ?? 00 00 49 89 D6 41 89 F7 48 89 FB 4C 8B 2D ?? ?? ?? ?? 49 8B 45 00 48 89 45 D0 80 3D ?? ?? ?? ?? 00 0F 84 ?? ?? ?? ?? 48 89 DF E8 ?? ?? ?? ?? 48 85 C0 74";
const RETURN_FALSE: [u8; 3] = [0x31, 0xc0, 0xc3];

const VR_FLAG_NAME: &[u8] = b"\0DebugEnableVREmulator\0";
const STATE_GETTER_SLOT: usize = 0x28;
const EYE_INITIALIZER_SLOT: usize = 0xe8;
const FLAG_NAME_LENGTH: usize = 0x08;
const FLAG_VALUE_POINTER: usize = 0x10;

const DESCRIPTOR_NAME: usize = 1;
const DESCRIPTOR_UNUSED: usize = 2;
const DESCRIPTOR_ENABLED: usize = 4;
const DESCRIPTOR_KIND: usize = 5;
const DESCRIPTOR_FUNCTIONS: [usize; 3] = [16, 17, 21];
const DESCRIPTOR_WORDS: usize = 23;

pub struct Device {
    pub state_getter_slot: usize,
    pub eye_initializer: usize,
    pub flag_value: usize,
}

pub struct Hook {
    pub slot: usize,
    pub function: usize,
}

pub struct Image<'a> {
    code: &'a [u8],
    data: Vec<&'a [usize]>,
}

fn parse_pattern(text: &str) -> Vec<Option<u8>> {
    text.split(' ').map(|byte| u8::from_str_radix(byte, 16).ok()).collect()
}

fn matches_at(bytes: &[u8], pattern: &[Option<u8>]) -> bool {
    bytes.len() >= pattern.len() && pattern.iter().zip(bytes).all(|(wanted, actual)| wanted.is_none_or(|wanted| wanted == *actual))
}

fn positions<'a>(bytes: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let first = needle[0];
    bytes.iter().enumerate().filter(move |(at, byte)| **byte == first && bytes[*at..].starts_with(needle)).map(|(at, _)| at)
}

fn only<T>(mut found: impl Iterator<Item = T>, what: &str) -> Result<T> {
    let first = found.next().with_context(|| format!("{what} was not found"))?;
    if found.next().is_some() {
        bail!("{what} has more than one candidate");
    }
    Ok(first)
}

fn read_outside_image(address: usize, buffer: &mut [u8]) -> bool {
    let local = libc::iovec { iov_base: buffer.as_mut_ptr().cast(), iov_len: buffer.len() };
    let remote = libc::iovec { iov_base: address as *mut libc::c_void, iov_len: buffer.len() };
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == buffer.len() as isize }
}

fn is_short_string(address: usize, text: &str) -> bool {
    let mut buffer = [0u8; 24];
    address != 0
        && read_outside_image(address, &mut buffer)
        && buffer[0] as usize == text.len() * 2
        && buffer[1..].starts_with(text.as_bytes())
}

impl<'a> Image<'a> {
    pub fn of(library: &'a LoadedLibrary) -> Result<Image<'a>> {
        let code = library.executable_segment().context("libroblox.so has no code segment")?;
        let data = library.data_segments();
        Ok(Image { code, data })
    }

    fn function(&self, pattern: &str, what: &str) -> Result<usize> {
        let pattern = parse_pattern(pattern);
        let prefix: Vec<u8> = pattern.iter().map_while(|byte| *byte).collect();
        let found = positions(self.code, &prefix).filter(|&at| matches_at(&self.code[at..], &pattern));
        only(found, what).map(|at| self.code.as_ptr() as usize + at)
    }

    fn slots_holding(&self, value: usize) -> impl Iterator<Item = usize> {
        self.data.iter().flat_map(move |words| words.iter().filter(move |word| **word == value).map(|word| word as *const usize as usize))
    }

    fn word(&self, address: usize) -> Option<usize> {
        self.data.iter().find_map(|words| words.get(address.checked_sub(words.as_ptr() as usize)? / size_of::<usize>()).copied())
    }

    fn holds_code(&self, address: usize) -> bool {
        self.code.as_ptr_range().contains(&(address as *const u8))
    }

    pub fn device(&self) -> Result<Device> {
        let getter = self.function(STATE_GETTER, "the VR device's state getter")?;
        let state_getter_slot = only(self.slots_holding(getter), "the VR device's method table")?;
        let eye_initializer = self.function(EYE_INITIALIZER, "the VR device's eye initializer")?;
        if self.word(state_getter_slot - STATE_GETTER_SLOT + EYE_INITIALIZER_SLOT) != Some(eye_initializer) {
            bail!("the VR device's methods are in a different order");
        }
        let name = only(positions(self.code, VR_FLAG_NAME), "the VR emulator flag's name")? + 1 + self.code.as_ptr() as usize;
        let name_length = VR_FLAG_NAME.len() - 2;
        let values = self.slots_holding(name).filter_map(|slot| {
            let value = self.word(slot + FLAG_VALUE_POINTER)?;
            (self.word(slot + FLAG_NAME_LENGTH) == Some(name_length) && self.word(value & !7).is_some()).then_some(value)
        });
        let flag_value = only(values, "the VR emulator flag")?;
        Ok(Device { state_getter_slot, eye_initializer, flag_value })
    }

    pub fn motor_intensity_reader(&self) -> Result<usize> {
        self.function(MOTOR_INTENSITY_READER, "the hand motor value reader")
    }

    fn callback(&self, pattern: &str, what: &str) -> Result<Hook> {
        let function = self.function(pattern, what)?;
        Ok(Hook { slot: only(self.slots_holding(function), what)?, function })
    }

    pub fn set_rendering(&self) -> Result<Hook> {
        self.callback(SET_RENDERING, "the VR menu's rendering callback")
    }

    pub fn set_capture(&self) -> Result<Hook> {
        self.callback(SET_CAPTURE, "the VR menu's capture callback")
    }

    pub fn returns_false(&self, function: usize) -> bool {
        self.code[function - self.code.as_ptr() as usize..].starts_with(&RETURN_FALSE)
    }

    pub fn script_method(&self, name: &str) -> Option<Hook> {
        let descriptors = self.data.iter().flat_map(|words| words.windows(DESCRIPTOR_WORDS));
        let descriptor = descriptors
            .filter(|words| words[DESCRIPTOR_UNUSED] == 0 && words[DESCRIPTOR_ENABLED] == 1 && self.word(words[0]).is_some())
            .find(|words| is_short_string(words[DESCRIPTOR_NAME], name) && is_short_string(words[DESCRIPTOR_KIND], "Function"))?;
        let slot = DESCRIPTOR_FUNCTIONS.into_iter().find(|&at| self.holds_code(descriptor[at]) && descriptor[at + 1] == 0)?;
        Some(Hook { slot: &descriptor[slot] as *const usize as usize, function: descriptor[slot] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_with_gaps_and_must_be_unique() {
        let code = [0x90, 0x55, 0x48, 0x01, 0xc3, 0x55, 0x48, 0x02, 0x90];
        let image = Image { code: &code, data: Vec::new() };
        let start = code.as_ptr() as usize;
        assert_eq!(image.function("55 48 ?? C3", "x").unwrap(), start + 1);
        assert!(image.function("55 48", "x").is_err_and(|error| error.to_string().contains("more than one")));
        assert!(image.function("55 49", "x").is_err_and(|error| error.to_string().contains("not found")));
    }

    fn short_string(text: &str) -> [u8; 24] {
        let mut bytes = [0u8; 24];
        bytes[0] = text.len() as u8 * 2;
        bytes[1..=text.len()].copy_from_slice(text.as_bytes());
        bytes
    }

    #[test]
    fn a_script_method_is_found_by_name_and_kind() {
        let code = [0x31, 0xc0, 0xc3, 0xcc];
        let (name, other, kind) = (short_string("IsVRAppBuild"), short_string("SetMotor"), short_string("Function"));
        let mut words = vec![0usize; 64];
        for (start, name) in [(4, &other), (32, &name)] {
            words[start] = words.as_ptr() as usize;
            words[start + DESCRIPTOR_NAME] = name.as_ptr() as usize;
            words[start + DESCRIPTOR_ENABLED] = 1;
            words[start + DESCRIPTOR_KIND] = kind.as_ptr() as usize;
            words[start + 21] = code.as_ptr() as usize;
        }
        words[2 + DESCRIPTOR_NAME] = 0x10;
        let image = Image { code: &code, data: vec![&words] };
        let hook = image.script_method("IsVRAppBuild").unwrap();
        assert_eq!(hook.slot, &words[32 + 21] as *const usize as usize);
        assert!(image.returns_false(hook.function));
        assert!(image.script_method("Missing").is_none());
    }
}
