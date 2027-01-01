use fota_utils::{fota_base_dir, fota_filename, fota_versions_dir};

#[test]
fn paths_on_the_mounted_sd_card() {
    assert_eq!(fota_base_dir(), "/sd/firmware");
    assert_eq!(fota_versions_dir(), "/sd/firmware/versions");
    assert_eq!(fota_filename("v1"), "/sd/firmware/versions/v1");
}
