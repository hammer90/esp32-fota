use log::error;
use sha2::{Digest, Sha256};

use crate::FotaImageError;

/// Recommended length of the chunks when reading images, a flash sector and multiple SD card blocks.
pub const CHUNK_LEN: usize = 4096;

const HASH_LEN: usize = 32;

/// Validates an app image chunk by chunk, the last 32 bytes of an image are the SHA-256 of everything before.
#[derive(Default)]
pub struct ImageVerifier {
    hasher: Sha256,
    tail: [u8; HASH_LEN],
    tail_len: usize,
}

impl ImageVerifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, chunk: &[u8]) {
        let kept_from_chunk = chunk.len().min(HASH_LEN);
        let (hashable, new_tail) = chunk.split_at(chunk.len() - kept_from_chunk);
        let expelled = (self.tail_len + kept_from_chunk).saturating_sub(HASH_LEN);

        self.hasher.update(&self.tail[..expelled]);
        self.hasher.update(hashable);

        self.tail.copy_within(expelled..self.tail_len, 0);
        let kept_from_tail = self.tail_len - expelled;
        self.tail_len = kept_from_tail + kept_from_chunk;
        self.tail[kept_from_tail..self.tail_len].copy_from_slice(new_tail);
    }

    pub fn finish(self) -> Result<(), FotaImageError> {
        if self.tail_len < HASH_LEN {
            return Err(FotaImageError::TooShort);
        }

        let calculated_hash: [u8; HASH_LEN] = self.hasher.finalize().into();
        if calculated_hash != self.tail {
            error!(
                "hashes are different, {:?} != {:?}",
                calculated_hash, self.tail
            );
            return Err(FotaImageError::InvalidHash);
        }
        Ok(())
    }
}
