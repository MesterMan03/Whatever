//! The OS loader maps the build-time compiled engine VM as immutable code with
//! the rest of the player. Mods can supply only ordinary JS/TS, never this image.
#[path = "../../tools/xbox-player/vm-config.rs"]
mod settings;
use anyhow::{Result, ensure};
use std::{ptr::NonNull, sync::Arc};
use wasmtime::{CustomCodeMemory, Engine, Module};
const N: usize = include_bytes!(env!("WHATEVER_LINKED_GUEST")).len();
#[repr(C, align(4096))]
struct Image([u8; N]);
#[unsafe(link_section = ".text$whatever_vm")]
static IMAGE: Image = Image(*include_bytes!(env!("WHATEVER_LINKED_GUEST")));
struct LinkedImage;
impl CustomCodeMemory for LinkedImage {
    fn required_alignment(&self) -> usize {
        4096
    }
    fn publish_executable(&self, ptr: *const u8, len: usize) -> wasmtime::Result<()> {
        let start = IMAGE.0.as_ptr() as usize;
        let offset = (ptr as usize).checked_sub(start);
        wasmtime::ensure!(
            offset
                .and_then(|v| v.checked_add(len))
                .is_some_and(|end| end <= N),
            "code outside linked engine VM"
        );
        // The PE loader already made this part of .text read/execute.
        Ok(())
    }
    fn unpublish_executable(&self, _: *const u8, _: usize) -> wasmtime::Result<()> {
        // Immutable for the entire lifetime of the loaded DLL.
        Ok(())
    }
}
pub fn load() -> Result<(Engine, Module)> {
    ensure!(
        (IMAGE.0.as_ptr() as usize).is_multiple_of(4096),
        "misaligned VM image"
    );
    let mut config = settings::config()?;
    config.with_custom_code_memory(Some(Arc::new(LinkedImage)));
    let engine = Engine::new(&config)?;
    // SAFETY: IMAGE is produced by the same pinned Wasmtime build from the fixed
    // engine guest. It is compiled into this DLL, immutable and process-lived.
    let module = unsafe { Module::deserialize_raw(&engine, NonNull::from(&IMAGE.0[..])) }?;
    Ok((engine, module))
}
