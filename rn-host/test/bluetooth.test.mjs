import { test } from "node:test";
import assert from "node:assert/strict";
import { setImmediate as turn } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { loadScreen } from "../src/render.mjs";
import { createRnServer } from "../src/server.mjs";
import { Session } from "../src/session.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const STRAP = {
  id: "strap",
  name: "Strap 7",
  services: { "180D": { "2A37": { properties: ["notify"] }, "2A39": { properties: ["write"] } } },
};

// ---- a whole screen, driven over HTTP ---------------------------------------

async function openScreen(t, os) {
  process.env.SURFACE_RN_ROOT = root;
  const server = createRnServer();
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  t.after(() => server.close());
  const base = `http://127.0.0.1:${server.address().port}/sessions`;
  const call = (method, path, body) =>
    fetch(base + path, {
      method,
      headers: { "Content-Type": "application/json" },
      body: body && JSON.stringify(body),
    }).then((r) => r.json());
  const opened = await call("POST", "", { path: "examples/HeartRate.jsx", os });
  return {
    opened,
    press: (target) => call("POST", `/${opened.id}/press`, { target }),
    bluetooth: (body) => call(body ? "POST" : "GET", `/${opened.id}/bluetooth`, body),
  };
}

// The text of every element, pop-up included.
const texts = (frame) => {
  const walk = (node) => [node.text, ...(node.children ?? []).flatMap(walk)].filter(Boolean);
  return walk(frame.spec.screens.home.body);
};
const labels = (frame) => frame.interactive.map((e) => e.label);

test("a Bluetooth screen asks, scans, connects, shows readings and writes", async (t) => {
  const { opened, press, bluetooth } = await openScreen(t);
  assert.equal(opened.dialog, "HeartRate would like to use Bluetooth");
  assert.deepEqual(labels(opened), ["Don't Allow", "Allow"], "the pop-up covers the app");
  assert.ok(texts(opened).includes("Bluetooth: Unknown"));
  assert.match((await press("Scan")).error, /pop-up is open/);

  const allowed = await press("Allow");
  assert.equal(allowed.dialog, null);
  assert.ok(texts(allowed).includes("Bluetooth: PoweredOn"));

  await bluetooth({ action: "add", device: STRAP });
  await bluetooth({ action: "add", device: { name: "Lamp", services: { "1812": {} } } });
  const found = await press("Scan");
  assert.deepEqual(labels(found), ["Scan", "Connect Strap 7"], "the scan filters by service");
  // A device that comes into range during the scan shows up too.
  const late = await bluetooth({ action: "add", device: { ...STRAP, id: "late", name: "Late" } });
  assert.deepEqual(labels(late), ["Scan", "Connect Strap 7", "Connect Late"]);

  assert.ok(texts(await press("Connect Strap 7")).includes("Connected to Strap 7"));
  const reading = { action: "send", device: "strap", service: "180D", characteristic: "2A37", value: [0, 72] };
  const read = await bluetooth(reading);
  assert.equal(read.delivered, 1);
  assert.ok(texts(read).includes("72 bpm"));

  await press("Reset energy");
  const { devices, scanning } = await bluetooth();
  assert.equal(scanning, false);
  assert.deepEqual(devices[0].writes.map((w) => [w.characteristic.slice(4, 8), w.value]), [["2a39", "AQ=="]]);

  const lost = await bluetooth({ action: "disconnect", device: "strap" });
  assert.ok(texts(lost).includes("Connection lost"));
  assert.ok(texts(lost).includes("--"));
  assert.equal((await bluetooth(reading)).delivered, 0, "nobody listens any more");
  assert.deepEqual(lost.errors, []);
  assert.deepEqual(lost.missing, []);
});

test("the screen sees a refusal, and Bluetooth turned off", async (t) => {
  const refused = await openScreen(t);
  assert.ok(texts(await refused.press("Don't Allow")).includes("Bluetooth: Unauthorized"));
  assert.ok(texts(await refused.press("Scan")).includes("Device is not authorized to use BluetoothLE"));

  const off = await openScreen(t);
  await off.press("Allow");
  await off.bluetooth({ action: "add", device: STRAP });
  await off.press("Scan");
  const frame = await off.bluetooth({ action: "power", on: false });
  assert.equal(frame.bluetooth.state, "PoweredOff");
  assert.ok(texts(frame).includes("BluetoothLE is powered off"));
  assert.equal((await refused.bluetooth()).devices.length, 0, "each session has its own radio");
});

test("as Android, the app itself asks, and may ask twice", async (t) => {
  const { opened, press, bluetooth } = await openScreen(t, "android");
  assert.equal(opened.dialog, null);
  assert.ok(texts(opened).includes("Bluetooth: PoweredOn"));
  await bluetooth({ action: "add", device: STRAP });

  assert.match((await press("Scan")).dialog, /nearby devices/);
  assert.ok(texts(await press("Don't Allow")).includes("Bluetooth is not allowed"));
  await press("Scan");
  assert.ok(labels(await press("Allow")).includes("Connect Strap 7"));
});

test("a bad control request is refused with its reason", async (t) => {
  const { bluetooth } = await openScreen(t);
  await bluetooth({ action: "add", device: STRAP });
  const refusals = [
    [{ action: "explode" }, /action must be/],
    [{ action: "add" }, /needs a device/],
    [{ action: "add", device: STRAP }, /already a device strap/],
    [{ action: "add", device: { services: { heart: {} } } }, /Not a Bluetooth UUID: heart/],
    [{ action: "add", device: { services: { "180D": { "2A37": { properties: ["shout"] } } } } }, /unknown property shout/],
    [{ action: "send", device: "nope" }, /no such device: nope/],
    [{ action: "send", device: "strap", service: "180D", characteristic: "2A00", value: [1] }, /no characteristic 2A00/],
    [{ action: "send", device: "strap", service: "180D", characteristic: "2A37", value: [300] }, /Not base64/],
    [{ action: "disconnect", device: "strap" }, /not connected/],
    [{ action: "power" }, /true or false/],
  ];
  for (const [request, reason] of refusals) assert.match((await bluetooth(request)).error, reason);
  assert.match((await openScreen(t, "windows")).opened.error, /os must be one of/);
});

// ---- the library, as an app calls it ----------------------------------------

async function openProbe(t, os) {
  const [name, Component, system] = await loadScreen(fileURLToPath(new URL("./fixtures/BleProbe.jsx", import.meta.url)), { os });
  const session = new Session(name, Component, system);
  t.after(() => session.close());
  return { session, system, radio: system.bluetooth, ...globalThis.probe };
}

async function connectedProbe(t) {
  const probe = await openProbe(t);
  const manager = new probe.ble.BleManager();
  probe.session.press("system-allow");
  probe.radio.control({
    action: "add",
    device: { id: "d", name: "D", services: { "180F": { "2A19": { value: [80] }, "2A1A": { properties: ["write"] } } } },
  });
  await manager.connectToDevice("d");
  return { ...probe, manager };
}

const failsWith = (promise, code) => assert.rejects(promise, (error) => error.errorCode === code);

test("operations fail with the library's error codes", async (t) => {
  const { manager, ble, radio } = await connectedProbe(t);
  const E = ble.BleErrorCode;
  await failsWith(manager.connectToDevice("d"), E.DeviceAlreadyConnected);
  await failsWith(manager.connectToDevice("x"), E.DeviceNotFound);
  await failsWith(manager.readCharacteristicForDevice("d", "180F", "2A19"), E.ServicesNotDiscovered);
  const device = await manager.discoverAllServicesAndCharacteristicsForDevice("d");
  await failsWith(device.readCharacteristicForService("180A", "2A19"), E.ServiceNotFound);
  await failsWith(device.readCharacteristicForService("180F", "2A00"), E.CharacteristicNotFound);
  await failsWith(device.readCharacteristicForService("180F", "2A1A"), E.CharacteristicReadFailed);
  await failsWith(device.writeCharacteristicWithResponseForService("180F", "2A19", "not base64!"), E.CharacteristicInvalidDataFormat);
  await failsWith(device.writeCharacteristicWithoutResponseForService("180F", "2A1A", "AQ=="), E.CharacteristicWriteFailed);
  radio.control({ action: "power", on: false });
  await failsWith(device.connect(), E.BluetoothPoweredOff);
  radio.control({ action: "power", on: true });
  await failsWith(device.readRSSI(), E.DeviceNotConnected);
  await manager.destroy();
  await failsWith(manager.state(), E.BluetoothManagerDestroyed);
});

test("services, characteristics and values read back, and devices print", async (t) => {
  const { manager, ble } = await connectedProbe(t);
  const device = await manager.discoverAllServicesAndCharacteristicsForDevice("d");
  const [service] = await device.services();
  assert.equal(service.uuid, ble.fullUUID("180F"));
  const [level] = await service.characteristics();
  assert.equal((await level.read()).value, "UA==");
  assert.equal((await level.writeWithResponse("Ag==")).value, "Ag==");
  assert.equal((await device.readCharacteristicForService("180f", "2a19")).value, "Ag==");
  assert.equal((await manager.connectedDevices(["180F"]))[0].id, "d");
  assert.equal((await device.requestMTU(9000)).mtu, 517);
  assert.equal(JSON.parse(JSON.stringify(device)).name, "D");
});

test("a monitor stops on remove, cancel and disconnect", async (t) => {
  const { manager, radio } = await connectedProbe(t);
  const device = await manager.discoverAllServicesAndCharacteristicsForDevice("d");
  const heard = [];
  const listen = (tx) =>
    device.monitorCharacteristicForService("180F", "2A19", (error, c) => heard.push(error ? error.errorCode : c.value), tx);
  const send = () => radio.control({ action: "send", device: "d", service: "180F", characteristic: "2A19", value: [1] });

  const notifying = async () => (await device.characteristicsForService("180F"))[0].isNotifying;
  assert.equal(await notifying(), false);
  const subscription = listen();
  assert.equal(await notifying(), true);
  assert.equal(send().delivered, 1);
  subscription.remove();
  assert.equal(send().delivered, 0);
  listen("tx");
  await manager.cancelTransaction("tx");
  listen();
  radio.control({ action: "disconnect", device: "d" });
  assert.deepEqual(heard, ["AQ==", 2, 201]);
});

test("what is not simulated is named, and a listener's bug is reported", async (t) => {
  const { manager, session, RN } = await connectedProbe(t);
  await assert.rejects(manager.enable(), /does not simulate BleManager.enable/);
  void RN.NativeModules;
  assert.deepEqual(session.spec().missing, ["BleManager.enable", "NativeModules"]);

  manager.onStateChange(() => { throw new Error("listener bug"); }, true);
  await turn();
  assert.deepEqual(session.spec().errors, ["listener bug"]);
});

test("PermissionsAndroid groups, remembers and gives up like Android", async (t) => {
  const { PermissionsAndroid: P, Platform, session } = await openProbe(t, "android");
  assert.equal(Platform.OS, "android");
  assert.equal(Platform.select({ ios: 1, android: 2 }), 2);
  const { BLUETOOTH_SCAN: scan, BLUETOOTH_CONNECT: connect, CAMERA: camera } = P.PERMISSIONS;

  const both = P.requestMultiple([scan, camera]);
  assert.match(session.spec().dialog, /nearby devices/);
  session.press("system-allow");
  assert.equal(session.spec().dialog, "Allow Probe to use camera?");
  session.press("system-deny");
  assert.deepEqual(await both, { [scan]: "granted", [camera]: "denied" });
  assert.equal(await P.request(connect), "granted", "one answer covers the group");
  assert.deepEqual([await P.check(connect), await P.check(camera)], [true, false]);

  const again = P.request(camera);
  session.press("system-deny");
  assert.equal(await again, "denied");
  assert.equal(await P.request(camera), "never_ask_again");
});
