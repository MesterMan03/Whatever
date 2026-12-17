//! The iPhone exporter rejects protected packs. No key or encryption code
//! exists on this target, including in the shared archive writer.
use super::PackPassword;
use anyhow::{Result, bail};

pub(super) enum Cipher {}
impl Cipher {
    pub fn fresh(_: &PackPassword) -> Result<(Self, [u8; 16])> {
        bail!("iPhone builds require plain WPAK files")
    }
    pub fn derive(_: &PackPassword, _: &[u8]) -> Result<Self> {
        bail!("iPhone builds require plain WPAK files")
    }
    pub fn seal(&self, _: u64, _: &[u8], _: &mut [u8]) -> Result<()> {
        match *self {}
    }
    pub fn open(&self, _: u64, _: &[u8], _: &mut [u8]) -> Result<()> {
        match *self {}
    }
}
