use embedded_fatfs::NullTimeProvider;
use fota_utils::{
    fatfs::{verify_image, write_version, ImageError, Version},
    paths::{TARGET_VERSION_FILE, VERSIONS_DIR},
    FotaImageError,
};
use no_std_sdcard::{mount_first_fat32_partition, simulated::MemoryCard};

const LARGER_THAN_A_CHUNK: &[u8] = include_bytes!("assets/blockstart.bin");

fn verify(image: &[u8]) -> Result<u32, FotaImageError> {
    let mut card = MemoryCard::with_fat32_partition(32);
    card.write_file("firmware/versions/v1", image);
    block_on(async {
        let volume = mount_first_fat32_partition(card, NullTimeProvider::new())
            .await
            .unwrap();
        let versions = volume.root_dir().open_dir(VERSIONS_DIR).await.unwrap();
        verify_image(&versions, &Version::try_from("v1").unwrap())
            .await
            .map_err(|e| match e {
                ImageError::Invalid(e) => e,
                ImageError::SdCard(e) => panic!("{e:?}"),
            })
    })
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn valid_image_has_a_length() {
    assert_eq!(
        verify(LARGER_THAN_A_CHUNK),
        Ok(LARGER_THAN_A_CHUNK.len() as u32)
    );
}

#[test]
fn invalid_images_are_detected() {
    let invalid = include_bytes!("assets/invalid.bin");

    assert_eq!(verify(invalid), Err(FotaImageError::InvalidHash));
    assert_eq!(verify(&[]), Err(FotaImageError::TooShort));
}

#[test]
fn version_replaces_the_whole_file() {
    let mut card = MemoryCard::with_fat32_partition(32);
    card.write_file(TARGET_VERSION_FILE, b"a-longer-version\n");

    block_on(async {
        let volume = mount_first_fat32_partition(&mut card, NullTimeProvider::new())
            .await
            .unwrap();
        let version = Version::try_from("v2").unwrap();
        write_version(&volume.root_dir(), TARGET_VERSION_FILE, &version)
            .await
            .unwrap();
        volume.flush().await.unwrap();
    });

    assert_eq!(card.read_file(TARGET_VERSION_FILE).unwrap(), b"v2");
}
