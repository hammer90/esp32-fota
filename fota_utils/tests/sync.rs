use std::fs::OpenOptions;

use fota_utils::verify_image_read;

#[test]
fn short() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/short.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}

#[test]
fn oneblock() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/oneblock.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}

#[test]
fn fourbytes() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/fourbytes.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}

#[test]
fn blockstart() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/blockstart.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}

#[test]
fn real_server() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("../server/server.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}

#[test]
fn real_axum_server() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("../axum-server/axum-server.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert!(result.is_ok());
}
