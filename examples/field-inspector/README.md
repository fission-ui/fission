# Field Inspector

Start with WO-1048. A technician is looking at a compressor and needs to
answer one question first: is this the right equipment? Scan the label or
read an NFC tag. The check passes only if the result matches the work order.

```sh
cargo run -p field-inspector
```

Open **Evidence** to add a photo and a voice note, then **Sensors** to take
a reading. You can copy a draft from **Report** at any point. Marking it ready
requires all four checks. The report stays in memory; no server receives it.
Switching orders clears the previous inspection.

On a wide display the order list stays beside the inspection. At phone width
use **Work orders** to get back to it. **Site & device checks** is optional.
It explains the permissions before you start. Device support varies; a browser
or desktop without a scanner won't produce a made-up scan.

## Run on a device

Run from the repository root. See the [Android](platforms/android/README.md)
and [iOS](platforms/ios/README.md) setup notes first.

```sh
fission devices --project-dir examples/field-inspector
fission run --target android --project-dir examples/field-inspector
fission run --target ios --project-dir examples/field-inspector
fission run --target web --project-dir examples/field-inspector
```

## Follow one scan

[The verification panel](src/components/verify_panel.rs) binds a button to
a reducer. [The reducer](src/model/verification.rs) asks for camera access
before it starts a barcode scan. It also checks the request ID before it
applies a result. What happens if you move on to the next order while a scan
is in flight? The result belongs to the old order and is ignored.

[The entry point](src/lib.rs) wires those requests to host providers.
[The report actions](src/model/inspection.rs) use the same pattern for
the clipboard. The [responsive tests](tests/work_orders.rs) drive the app
through the work order list and the inspection.

## Test without field equipment

```sh
cargo test -p field-inspector
FISSION_FIELD_INSPECTOR_DEMO_HOSTS=1 cargo run -p field-inspector --features demo-hosts
cargo test -p field-inspector --features demo-hosts --test live_e2e -- --ignored --nocapture
```

The last two commands opt into in-memory device providers on a desktop.
The LiveTest needs a display and sets the environment flag itself. Neither
command verifies a physical camera, NFC reader or the permissions on a phone.

## Take a temperature reading

Select **WO-1048**, then **Sensors → Scan nearby devices**. Connect to
**CMP-7A-2219** and choose **Read telemetry**. With the demo hosts enabled
you'll get **3.8 °C**. Checking the site Wi-Fi is optional. It doesn't give
the app permission to scan for Bluetooth devices, or vice versa.

The example uses a private bridge protocol, not a standard thermometer profile.
The service UUID comes from the work order in [data.rs](src/data.rs). The
[temperature characteristic](src/model/sensors.rs) carries UTF-8 bytes such as
`CMP-7A-2219,3.8`. A malformed number or another unit's identifier can't
complete this task. Change orders while connecting and the inspector releases
the old connection instead of attaching it to the new order.
