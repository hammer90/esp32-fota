#![cfg_attr(not(feature = "std"), no_std)]

#[cfg(feature = "embedded-fatfs")]
pub mod fatfs;
mod image;
#[cfg(feature = "ota-data")]
pub mod ota_data;
pub mod paths;
#[cfg(feature = "std")]
mod sd_card;

pub use image::{ImageVerifier, CHUNK_LEN};
#[cfg(feature = "std")]
pub use sd_card::*;

#[derive(Debug, PartialEq, Eq)]
pub enum FotaImageError {
    #[cfg(feature = "std")]
    Io(std::io::ErrorKind),
    TooShort,
    InvalidHash,
}

impl core::fmt::Display for FotaImageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}", self)
    }
}

impl core::error::Error for FotaImageError {}

#[cfg(feature = "std")]
impl From<std::io::Error> for FotaImageError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.kind())
    }
}
