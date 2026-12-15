//! Shader Model 5 bytecode for the Xbox archive and trusted, built-in
//! Windows compute shaders. All source is supplied in memory, no includes.
use anyhow::{Context, Result};
use std::ffi::CString;
use windows::{
    Win32::Graphics::Direct3D::{Fxc, ID3DBlob},
    core::PCSTR,
};

fn copy(blob: &ID3DBlob) -> Vec<u8> {
    // SAFETY: the blob owns its entire range for the duration of this copy.
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
    .to_vec()
}

pub(super) fn compile(hlsl: &str, name: &str, profile: &str, flags: u32) -> Result<Vec<u8>> {
    let entry = CString::new(name)?;
    let target = CString::new(profile)?;
    let mut blob = None;
    let mut diagnostics = None;
    // SAFETY: all inputs remain valid until D3DCompile returns. No filesystem
    // accessor, preprocessor include handler or application macros are supplied.
    unsafe {
        Fxc::D3DCompile(
            hlsl.as_ptr().cast(),
            hlsl.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            flags,
            0,
            &mut blob,
            Some(&mut diagnostics),
        )
    }
    .with_context(|| {
        let bytes = diagnostics.as_ref().map(copy).unwrap_or_default();
        let explanation = String::from_utf8_lossy(&bytes);
        format!(
            "compile {profile} entry {name}: {}",
            explanation.trim_end_matches('\0')
        )
    })?;
    Ok(copy(&blob.context("FXC returned no bytecode")?))
}
