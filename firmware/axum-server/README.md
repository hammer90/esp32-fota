Generate image with

```
espflash save-image --partition-table ../loader/partitions.csv --target-app-partition ota_0 --chip esp32 ../target/xtensa-esp32-espidf/debug/axum-server axum-server.bin
```

Upload with

```
curl -v -X POST fota-server/firmware/<version> --data-binary "@axum-server.bin" -H "Content-Type: application/octet-stream"
```

Note that the following might upload incomplete data

```
curl -v -X POST fota-server/firmware/<version> -d @axum-server.bin -H "Content-Type: application/octet-stream"
```

Activate with

```
curl -v -X POST fota-server/firmware/<version>/activate -d ""
```

Force a boot into loader with
```
espflash erase-parts --partition-table ../loader/partitions.csv otadata
```
