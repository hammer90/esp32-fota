use tokio::fs::File;

use fota_utils::verify_image_async_read;

// use 'cargo test --features "async" to run this file

#[tokio::test]
async fn short() {
    let mut file = File::open("tests/assets/short.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn oneblock() {
    let mut file = File::open("tests/assets/oneblock.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn fourbytes() {
    let mut file = File::open("tests/assets/fourbytes.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn blockstart() {
    let mut file = File::open("tests/assets/blockstart.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn real_server() {
    let mut file = File::open("../server/server.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn real_axum_server() {
    let mut file = File::open("../axum-server/axum-server.bin").await.unwrap();

    let result = verify_image_async_read(&mut file).await;

    assert!(result.is_ok());
}
