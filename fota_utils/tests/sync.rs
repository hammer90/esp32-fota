use std::fs::OpenOptions;

use fota_utils::{verify_image_read, FotaImageError};

#[test]
fn short() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/short.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn oneblock() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/oneblock.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn fourbytes() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/fourbytes.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn blockstart() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/blockstart.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn real_server() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("../firmware/server/server.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn real_axum_server() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("../firmware/axum-server/axum-server.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn real_no_std_server() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("../no_std_server/no_std_server.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Ok(()));
}

#[test]
fn invalid_hash() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/invalid.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Err(FotaImageError::InvalidHash));
}

#[test]
fn too_short() {
    let mut file = OpenOptions::new()
        .read(true)
        .open("tests/assets/tooshort.bin")
        .unwrap();

    let result = verify_image_read(&mut file);

    assert_eq!(result, Err(FotaImageError::TooShort));
}
