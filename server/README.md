Generate image with

```
espflash save-image -T ../loader/partitions.csv --target-app-partition ota_0 --chip esp32 target/xtensa-esp32-espidf/debug/server server.bin
```

Upload with, when placing firmware directly on the card make sure version name is not to long.

```
curl -v -X POST fota-server/firmware/<version> --data-binary "@server.bin" -H "Content-Type: application/octet-stream" -H Expect:
```

Note that the following might upload incomplete data

```
curl -v -X POST fota-server/firmware/<version> -d @server.bin -H "Content-Type: application/octet-stream"
```

Activate with

```
curl -v -X POST fota-server/firmware/<version>/activate -d ""
```
