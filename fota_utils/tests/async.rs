use tokio::fs::File;

use fota_utils::{verify_image_async_read, FotaImageError};

// use 'cargo test --features "async" to run this file

#[tokio::test]
async fn short() {
    let mut file = File::open("tests/assets/short.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn oneblock() {
    let mut file = File::open("tests/assets/oneblock.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn fourbytes() {
    let mut file = File::open("tests/assets/fourbytes.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn blockstart() {
    let mut file = File::open("tests/assets/blockstart.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn real_server() {
    let mut file = File::open("../firmware/server/server.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn real_axum_server() {
    let mut file = File::open("../firmware/axum-server/axum-server.bin")
        .await
        .unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn invalid_hash() {
    let mut file = File::open("tests/assets/invalid.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Err(FotaImageError::InvalidHash));
}

#[tokio::test]
async fn too_short() {
    let mut file = File::open("tests/assets/tooshort.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert_eq!(result, Err(FotaImageError::TooShort));
}
