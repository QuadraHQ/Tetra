use std::ops::Range;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

use super::saved::SavedCode;

const UNWIND_HEADER_ENCODING: [u8; 4] = [1, 0x1b, 0x03, 0x3b];
const UNWIND_ROW_SIZE: usize = 8;
const UNWIND_ROWS_START: usize = 12;
const UNWIND_ENTRY_LENGTH_AT: usize = 12;

#[derive(Clone, Copy)]
pub struct FunctionTable {
    header: usize,
    rows: usize,
}

impl FunctionTable {
    pub unsafe fn at(header: usize) -> Option<FunctionTable> {
        let encoding = unsafe { *(header as *const [u8; 4]) };
        let rows = unsafe { *((header + 8) as *const u32) } as usize;
        (encoding == UNWIND_HEADER_ENCODING && rows > 0).then_some(FunctionTable { header, rows })
    }

    fn row(&self, index: usize) -> (u64, usize) {
        let [start, entry] = unsafe { *((self.header + UNWIND_ROWS_START + index * UNWIND_ROW_SIZE) as *const [i32; 2]) };
        (self.header.wrapping_add_signed(start as isize) as u64, self.header.wrapping_add_signed(entry as isize))
    }

    fn rows_starting_by(&self, address: u64) -> usize {
        let (mut low, mut high) = (0, self.rows);
        while low < high {
            let middle = (low + high) / 2;
            if self.row(middle).0 <= address { low = middle + 1 } else { high = middle }
        }
        low
    }

    fn function_containing(&self, address: u64) -> Option<Range<u64>> {
        let (start, entry) = self.row(self.rows_starting_by(address).checked_sub(1)?);
        let length = unsafe { *((entry + UNWIND_ENTRY_LENGTH_AT) as *const u32) } as u64;
        (start..start + length).contains(&address).then_some(start..start + length)
    }

    fn next_function_after(&self, address: u64) -> Option<u64> {
        let next = self.rows_starting_by(address);
        (next < self.rows).then(|| self.row(next).0)
    }
}

const COMPILED_AS_IF_AT: u64 = 1 << 32;

pub fn slide(start: u64) -> u64 {
    start.wrapping_sub(COMPILED_AS_IF_AT)
}

pub struct Segment {
    pub addresses: Range<u64>,
    pub functions: Option<FunctionTable>,
    pub saved: Option<SavedCode>,
}

impl Segment {
    pub fn slide(&self) -> u64 {
        slide(self.addresses.start)
    }

    pub fn is_saved(&self, address: u64) -> bool {
        self.saved.as_ref().is_some_and(|saved| saved.holds(address))
    }

    pub fn function_containing(&self, address: u64) -> Option<Range<u64>> {
        self.functions?.function_containing(address)
    }

    pub fn end_of_undescribed_code(&self, address: u64) -> u64 {
        self.functions.and_then(|functions| functions.next_function_after(address)).map_or(self.addresses.end, |next| next.min(self.addresses.end))
    }
}

static SEGMENTS: AtomicPtr<Vec<&'static Segment>> = AtomicPtr::new(std::ptr::null_mut());
static CHANGES: Mutex<()> = Mutex::new(());

fn segments() -> &'static [&'static Segment] {
    unsafe { SEGMENTS.load(Ordering::Acquire).as_ref() }.map_or(&[], Vec::as_slice)
}

fn publish(segments: Vec<&'static Segment>) {
    SEGMENTS.store(Box::into_raw(Box::new(segments)), Ordering::Release);
}

pub fn add(segment: Segment) {
    let _changing = CHANGES.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = segments().to_vec();
    all.push(Box::leak(Box::new(segment)));
    publish(all);
}

pub fn segment_containing(address: u64) -> Option<&'static Segment> {
    segments().iter().copied().find(|segment| segment.addresses.contains(&address))
}

pub fn contains(address: u64) -> bool {
    segment_containing(address).is_some()
}
