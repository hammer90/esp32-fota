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
