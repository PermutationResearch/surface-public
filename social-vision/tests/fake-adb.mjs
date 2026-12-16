#!/usr/bin/env node
// Stands in for adb in tests: one phone, a fixed screen, and a log of every
// command that would have reached the device.
import { appendFileSync, readFileSync } from "node:fs";

const args = process.argv.slice(2);
const png = process.env.FAKE_ADB_PNG
  ? readFileSync(process.env.FAKE_ADB_PNG)
  : Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAwS2OUAAAAABJRU5ErkJggg==",
      "base64",
    );
const xml = `<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0">
<node index="0" text="" class="android.widget.FrameLayout" content-desc="" clickable="false" bounds="[0,0][1080,2400]">
<node index="0" text="Tom &amp; Ana&apos;s caf&#233;" class="android.widget.TextView" content-desc="" clickable="false" bounds="[40,200][1040,300]" />
<node index="1" text="" class="android.widget.ImageView" content-desc="Like" clickable="true" bounds="[60,1800][180,1920]" />
<node index="2" text="Add a comment…" class="android.widget.EditText" content-desc="" clickable="true" bounds="[200,1800][900,1920]" />
<node index="3" text="" class="android.view.View" content-desc="" clickable="false" bounds="[0,0][0,0]" />
</node></hierarchy>UI hierchary dumped to: /dev/tty`;

if (args[0] === "devices")
  process.stdout.write(
    "List of devices attached\nFAKE1                  device usb:1-1 product:panther model:Pixel_7 device:panther transport_id:1\nFAKE2                  unauthorized usb:1-2 transport_id:2\n\n",
  );
else if (args[2] === "exec-out" && args[3] === "screencap") process.stdout.write(png);
else if (args[2] === "exec-out" && args[3] === "uiautomator") process.stdout.write(xml);
else if (args[2] === "shell") {
  if (process.env.FAKE_ADB_LOG) appendFileSync(process.env.FAKE_ADB_LOG, JSON.stringify(args) + "\n");
} else {
  process.stderr.write("fake adb: unknown command");
  process.exit(1);
}
