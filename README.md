# esp32-fota

[![CI](https://github.com/hammer90/esp32-fota/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hammer90/esp32-fota/actions/workflows/ci.yml)

FOTA: Firmware Over The Air

## Motivation

RUST esp firmware get larger than 2MB quite fast.
So a "factory app"+"ota 1"+"ota 2" partition layout does not fit on the 4MB flash most boards have.
But when there is anyway a µSD card attached, why not use this to store different firmware versions and flash them from a small factory app only? This allows OTA updates of apps up to 3MB (std loader)/3.8MB (no_std loader) image size.

## Repo setup

- fota_utils
  - utils to write+validate firmware images
  - optional features for no_std: firmware directory on SD cards (`embedded-fatfs`) and boot selection (`ota-data`)
- firmware/loader
  - the actual firmware loader crate
  - it mounts the SD cards
  - reads /SD/firmware/target and /SD/firmware/current
  - flashes a new firmware loaded from /SD/firmware/versions/{version} to the single ota partition if needed
- no_std_loader
  - sibling of firmware/loader based on esp-hal instead of ESP-IDF
  - does the same, but only needs a 256KB factory partition, this leaves 3.7MB instead of 3MB for the ota partition
- firmware/server
  - small sample implementation with a simple single threaded REST server
- firmware/axum-server
  - small sample implementation with a axum REST server
- no_std_server
  - sibling of firmware/axum-server based on esp-hal and the async no_std web framework [picoserve](https://crates.io/crates/picoserve)
  - same REST API and `/SD/config/wifi.ron`, but a much smaller image
- no_std_sdcard
  - mounts FAT32 formatted SD cards without ESP-IDF, also contains a simulated card for tests on the host
- esp_idf_style_logger
  - logger for esp-hal based firmware with the output format of ESP-IDF

## Flashing

To flash the loader and its configured bootloader run this from /firmware/loader:

```bash
cargo run -- --port <device>
```

Hints:
- some board+SD card setups require the µSD card to be removed during USB flashing
- when the new firmware version started up stable, `esp_ota_mark_app_valid_cancel_rollback` should be called.
  Otherwise the factory app partition (loader) is selected on next restart. It will do nothing but configuring the ota partition again for next boot and restart the chip, this increases the wear of the flash.
  - this setup allows rollbacks of the OTA partition by just replacing the content /SD/firmware/target without USB flashing
- the firmware should allow new firmware updates even if some other peripherals fail, a camera is not essential for this...

## no_std firmware

no_std_loader and no_std_server are standalone crates without a common workspace.
Cargo would merge the features of their dependencies, but the server needs a heap and the loader does not have one.

### Loader

The no_std loader is not part of the firmware workspace, but still uses its bootloader.
So build the firmware workspace once before running this from /no_std_loader:

```bash
cargo run --release -- --port <device>
```

Hints:
- only release builds fit into the factory partition
- it comes with its own partition table, the ota partition starts at another offset than the one of firmware/loader.
  After switching between the loaders the target firmware is flashed again from the SD card.
- use `no_std_loader/partitions.csv` when generating images larger than 3MB
- without a valid image in the ota partition the loader retries every 10s, this leaves time to re-insert the SD card

### Server

See [no_std_server/README.md](no_std_server/README.md), both loaders can flash its image.

### Tests

Everything not touching the hardware is tested on the host, run this from the top level folder (the `.cargo/config.toml` of the crates selects the ESP32 target otherwise):

```bash
cargo test --manifest-path no_std_loader/Cargo.toml --no-default-features
cargo test --manifest-path no_std_server/Cargo.toml --no-default-features
cargo test --manifest-path no_std_sdcard/Cargo.toml --features simulated
```
