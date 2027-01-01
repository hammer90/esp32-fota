# esp32-fota

Firmware updates for the ESP32 from an SD card: a small loader in the factory partition flashes the single OTA partition.
See README.md for the purpose of every crate, flashing and test commands.

## Structure

| Path | Toolchain | Notes |
|---|---|---|
| `firmware/` | esp, std (ESP-IDF) | cargo workspace |
| `no_std_loader/`, `no_std_server/` | esp, no_std (esp-hal) | standalone crates, each with an own lock file |
| `fota_utils/`, `no_std_sdcard/` | stable for the tests | libraries used by the firmware, no lock file |
| `esp_idf_style_logger/` | esp, no_std | library, only builds for the ESP32 |

- Do not put the no_std firmware into one workspace: cargo unifies dependency features, the `alloc` feature needed by the server breaks the loader, which has no heap.
- FOTA logic belongs to `fota_utils` (behind optional features), SD card access to `no_std_sdcard`. `no_std_sdcard` is meant to be reused in other repositories, too. Do not create "common" crates, a few duplicated lines are fine.
- `fota_utils` is already used by other repositories: never remove, rename or change anything public without asking, even if it is unused here.
- `no_std_loader` and `no_std_server` have an `esp32` default feature for everything touching the hardware. Logic goes into the lib part, which is tested on the host with `--no-default-features`.

## Checks

CI (`.github/workflows/ci.yml`) denies clippy warnings and checks the formatting of every crate.

- Host tests of the no_std crates have to be started from the top level folder with `--manifest-path`, see README.md.
- Firmware builds have to be started inside the crate (`no_std_*`) or workspace (`firmware`) directory.
- The `no_std_*` firmware is always built with `--release`. The loader has to fit into 256KB, check the image size after changes.
- `fota_utils/tests/sync.rs` and `async.rs` need the generated images of the servers, see the READMEs of the servers.
- Changes of SD card, flash, OTA data or WiFi code need a test on real hardware by the user.

## Dependency constraints

- The Xtensa toolchain is Rust 1.98. esp-hal 1.3, esp-rtos 0.5 and esp-radio 1.0.0-rc.0 need Rust 1.100, update them together.
- `embedded-fatfs` and `block-device-*` are pinned to one git revision, which has to be the same in all crates. Using `no_std_sdcard` with its `esp32` feature needs the `[patch.crates-io]` for `block-device-driver` in the final crate.
- simple-fatfs is no alternative yet: the release does not build for no_std, the git version panics for volumes >= 4GB and empty files.
- `OtaUpdater` of esp-bootloader-esp-idf needs two OTA partitions, hence `fota_utils::ota_data`.
- esp-radio needs opt-level 2 or 3.
- Prefer community crates over Espressif ones for everything above the hardware layer.
