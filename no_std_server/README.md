Build with

```
cargo build --release
```

Generate image with

```
espflash save-image --partition-table ../no_std_loader/partitions.csv --target-app-partition ota_0 --chip esp32 target/xtensa-esp32-none-elf/release/no_std_server no_std_server.bin
```

Upload with

```
curl -v -X POST fota-server/firmware/<version> --data-binary "@no_std_server.bin" -H "Content-Type: application/octet-stream"
```

The upload needs a `Content-Length`, chunked transfer encoding is not supported.

Activate with

```
curl -v -X POST fota-server/firmware/<version>/activate -d ""
```

List the uploaded versions with

```
curl -v fota-server/firmware
```

Force a boot into loader with
```
espflash erase-parts --partition-table ../no_std_loader/partitions.csv otadata
```

Differences to the ESP-IDF based servers:
- `/SD/config/tokio.ron` is not needed
- a lost WiFi connection is reestablished
- versions longer than 64 characters are rejected, the no_std loader does not support them

The bootloader complains about `multiple DROM segments` when it starts the image.
This is harmless, both segments share the same 64KB flash page which is mapped as a whole.
