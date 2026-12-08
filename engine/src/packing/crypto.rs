use super::PackPassword;
use anyhow::{Result, anyhow};
use ring::{
    aead, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use std::num::NonZeroU32;
use zeroize::Zeroizing;

pub(super) struct Cipher(aead::LessSafeKey);
impl Cipher {
    pub fn fresh(password: &PackPassword) -> Result<(Self, [u8; 16])> {
        let mut salt = [0; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| anyhow!("system randomness unavailable"))?;
        Ok((Self::derive(password, &salt)?, salt))
    }
    pub fn derive(password: &PackPassword, salt: &[u8]) -> Result<Self> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(600_000).expect("positive constant"),
            salt,
            password.bytes(),
            bytes.as_mut(),
        );
        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &bytes[..])
            .map_err(|_| anyhow!("invalid pack key"))?;
        Ok(Self(aead::LessSafeKey::new(key)))
    }
    // A fresh salt gives each archive an independent key. Offsets never repeat
    // within an archive. The index has its own nonce outside the payload range.
    fn nonce(id: u64) -> aead::Nonce {
        let mut bytes = [0u8; 12];
        bytes[4..].copy_from_slice(&id.to_le_bytes());
        aead::Nonce::assume_unique_for_key(bytes)
    }
    pub fn seal(&self, id: u64, aad: &[u8], bytes: &mut Vec<u8>) -> Result<()> {
        self.0
            .seal_in_place_append_tag(Self::nonce(id), aead::Aad::from(aad), bytes)
            .map_err(|_| anyhow!("could not encrypt pack record"))
    }
    pub fn open(&self, id: u64, aad: &[u8], bytes: &mut Vec<u8>) -> Result<()> {
        let len = self
            .0
            .open_in_place(Self::nonce(id), aead::Aad::from(aad), bytes)
            .map_err(|_| super::UnlockFailed)?
            .len();
        bytes.truncate(len);
        Ok(())
    }
}
