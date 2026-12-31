use fota_utils::{FotaImageError, ImageVerifier};

const VALID_IMAGE: &[u8] = include_bytes!("assets/fourbytes.bin");
const INVALID_IMAGE: &[u8] = include_bytes!("assets/invalid.bin");

fn verify_in_chunks(image: &[u8], chunk_len: usize) -> Result<(), FotaImageError> {
    let mut verifier = ImageVerifier::new();
    for chunk in image.chunks(chunk_len) {
        verifier.update(chunk);
    }
    verifier.finish()
}

#[test]
fn result_does_not_depend_on_chunk_size() {
    for chunk_len in (1..=100).chain([512, 4095, 4096, 4097]) {
        assert_eq!(verify_in_chunks(VALID_IMAGE, chunk_len), Ok(()));
        assert_eq!(
            verify_in_chunks(INVALID_IMAGE, chunk_len),
            Err(FotaImageError::InvalidHash)
        );
    }
}

#[test]
fn image_without_room_for_a_hash_is_too_short() {
    assert_eq!(verify_in_chunks(&[0; 31], 8), Err(FotaImageError::TooShort));
    assert_eq!(ImageVerifier::new().finish(), Err(FotaImageError::TooShort));
}
