use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{Result, anyhow};
use microlift::backend::CompiledRegion;
use microlift::core::link::{BlockLinkEntry, ENTRY_SIZE};
use microlift::core::symbol::{HostSymbol, HostSymbolKind};
use microlift::image::{CodeObject, GotTarget, RegionObject, TEXT_ALIGN, link};
use microlift::runtime::arena::CodeArena;
use microlift::runtime::jit::libcall;

const TABLE_ENTRY: usize = size_of::<u64>();

pub fn address_of(symbol: &HostSymbol) -> Option<u64> {
    (symbol.kind == HostSymbolKind::LibCall).then(|| libcall(symbol).ok()).flatten()
}

fn place_bytes(bytes: &[u8], alignment: u64) -> Result<u64> {
    let arena = CodeArena::global();
    let span = arena.code(bytes.len().max(1), alignment.max(1) as usize)?;
    arena.write(span, |memory| memory[..bytes.len()].copy_from_slice(bytes));
    Ok(span.exec as u64)
}

fn place_code(code: &CodeObject, value_of: impl Fn(&GotTarget, u64) -> Result<u64>) -> Result<u64> {
    let arena = CodeArena::global();
    let table = (code.targets.len() * TABLE_ENTRY).next_multiple_of(TEXT_ALIGN as usize);
    let span = arena.code(table + code.text.len(), TEXT_ALIGN as usize)?;
    let start = span.exec as u64;
    let text_start = start + table as u64;
    let values = code.targets.iter().map(|target| value_of(target, text_start)).collect::<Result<Vec<_>>>()?;
    let mut text = code.text.clone();
    link(&mut text, &code.refs, text_start, |index| start + index as u64 * TABLE_ENTRY as u64).map_err(|error| anyhow!("{error}"))?;
    arena.write(span, |memory| {
        let (entries, body) = memory.split_at_mut(table);
        entries.as_chunks_mut::<TABLE_ENTRY>().0.iter_mut().zip(values).for_each(|(entry, value)| *entry = value.to_ne_bytes());
        body.copy_from_slice(&text);
    });
    Ok(text_start)
}

#[derive(Default)]
pub struct Placement {
    shared: Mutex<HashMap<GotTarget, u64>>,
}

impl Placement {
    pub fn place(&self, region: &RegionObject, slide: u64) -> Result<CompiledRegion> {
        for (name, helper) in &region.helpers {
            self.share(GotTarget::Helper(name), || place_code(helper, |target, _| self.shared_value(target)))?;
        }
        for table in &region.tables {
            self.share(GotTarget::Table(table.name), || place_bytes(&table.bytes, table.align))?;
        }
        let link_cells = match region.meta.link_sites.len() {
            0 => std::ptr::null_mut(),
            count => CodeArena::global().data(count * ENTRY_SIZE as usize, ENTRY_SIZE as usize)?.cast::<BlockLinkEntry>(),
        };
        let start = place_code(&region.code, |target, text_start| match target {
            GotTarget::Cells => Ok(link_cells as u64),
            GotTarget::Body => Ok(text_start + region.link_target as u64),
            GotTarget::GuestAddress(address) => Ok(slide.wrapping_add(*address)),
            shared => self.shared_value(shared),
        })?;
        let at = |offset: u32| (start + offset as u64) as *const u8;
        Ok(CompiledRegion {
            entry: at(region.entry),
            link_target: at(region.link_target),
            link_cells,
            direct_entries: region.meta.direct_entries.iter().map(|&offset| at(offset)).collect(),
            parts: Vec::new(),
        })
    }

    fn share(&self, target: GotTarget, place: impl FnOnce() -> Result<u64>) -> Result<()> {
        if self.placed(&target).is_none() {
            let address = place()?;
            self.shared.lock().unwrap_or_else(|e| e.into_inner()).entry(target).or_insert(address);
        }
        Ok(())
    }

    fn placed(&self, target: &GotTarget) -> Option<u64> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).get(target).copied()
    }

    fn shared_value(&self, target: &GotTarget) -> Result<u64> {
        match target {
            GotTarget::Host(symbol) => address_of(symbol),
            other => self.placed(other),
        }
        .ok_or_else(|| anyhow!("translated code needs {target:?}, which nothing here provides"))
    }
}
