# esp32-fota

[![CI](https://github.com/hammer90/esp32-fota/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hammer90/esp32-fota/actions/workflows/ci.yml)

FOTA: Firmware Over The Air

## Motivation

RUST esp firmware get larger than 2MB quite fast.
So a "factory app"+"ota 1"+"ota 2" partition layout does not fit on the 4MB flash most boards have.
But when there is anyway a µSD card attached, why not use this to store different firmware versions and flash them from a small factory app only? This allows OTA updates of apps up to 3MB image size.

## Repo setup

- fota_utils
  - utils to write+validate firmware images
- firmware/loader
  - the actual firmware loader crate
  - it mounts the SD cards
  - reads /SD/firmware/target and /SD/firmware/current
  - flashes a new firmware loaded from /SD/firmware/versions/{version} to the single ota partition if needed
- no_std_loader
  - experimental sibling of firmware/loader based on esp-hal instead of ESP-IDF
  - does the same, but only needs a 256KB factory partition, this leaves 3.7MB instead of 3MB for the ota partition
- firmware/server
  - small sample implementation with a simple single threaded REST server
- firmware/axum-server
  - small sample implementation with a axum REST server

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

## no_std loader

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

Everything not touching the hardware is tested on the host, run this from the top level folder (`no_std_loader/.cargo/config.toml` selects the ESP32 target otherwise):

```bash
cargo test --manifest-path no_std_loader/Cargo.toml --no-default-features
```
