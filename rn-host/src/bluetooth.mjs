// A simulated Bluetooth LE radio and the fake devices around it. One side is
// used by the react-native-ble-plx stand-in (scan, connect, read, write,
// monitor), the other by whoever drives the session (control() and status()).
// There are no random delays or failures: things go wrong only when told to.

export const BleErrorCode = {
  UnknownError: 0,
  BluetoothManagerDestroyed: 1,
  OperationCancelled: 2,
  InvalidIdentifiers: 5,
  BluetoothUnauthorized: 101,
  BluetoothPoweredOff: 102,
  BluetoothInUnknownState: 103,
  DeviceConnectionFailed: 200,
  DeviceDisconnected: 201,
  DeviceAlreadyConnected: 203,
  DeviceNotFound: 204,
  DeviceNotConnected: 205,
  ServiceNotFound: 302,
  ServicesNotDiscovered: 303,
  CharacteristicWriteFailed: 401,
  CharacteristicReadFailed: 402,
  CharacteristicNotifyChangeFailed: 403,
  CharacteristicNotFound: 404,
  CharacteristicInvalidDataFormat: 406,
};

const MESSAGES = {
  BluetoothManagerDestroyed: "BleManager was destroyed",
  OperationCancelled: "Operation was cancelled",
  InvalidIdentifiers: "Not a Bluetooth UUID:",
  BluetoothUnauthorized: "Device is not authorized to use BluetoothLE",
  BluetoothPoweredOff: "BluetoothLE is powered off",
  BluetoothInUnknownState: "BluetoothLE is in unknown state",
  DeviceConnectionFailed: "Could not connect to device",
  DeviceDisconnected: "Disconnected from device",
  DeviceAlreadyConnected: "Already connected to device",
  DeviceNotFound: "No such device:",
  DeviceNotConnected: "Not connected to device",
  ServiceNotFound: "No such service:",
  ServicesNotDiscovered: "Services not discovered for device",
  CharacteristicWriteFailed: "Cannot write characteristic",
  CharacteristicReadFailed: "Cannot read characteristic",
  CharacteristicNotifyChangeFailed: "Cannot monitor characteristic",
  CharacteristicNotFound: "No such characteristic:",
  CharacteristicInvalidDataFormat: "Not base64 data:",
};

export class BleError extends Error {
  constructor(kind, detail = "") {
    super(`${MESSAGES[kind]} ${detail}`.trim());
    this.name = "BleError";
    this.errorCode = BleErrorCode[kind];
    this.attErrorCode = null;
    this.iosErrorCode = null;
    this.androidErrorCode = null;
    this.reason = null;
  }
}

// "180D" → "0000180d-0000-1000-8000-00805f9b34fb"
export function fullUUID(uuid) {
  const text = String(uuid).toLowerCase();
  if (/^[0-9a-f]{4}$/.test(text)) return `0000${text}-0000-1000-8000-00805f9b34fb`;
  if (/^[0-9a-f]{8}$/.test(text)) return `${text}-0000-1000-8000-00805f9b34fb`;
  if (/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(text)) return text;
  throw new BleError("InvalidIdentifiers", uuid);
}

// Values travel as base64, as in react-native-ble-plx. An agent may also give
// a list of byte numbers.
function toBase64(value) {
  if (value == null) return null;
  if (Array.isArray(value) && value.every((b) => Number.isInteger(b) && b >= 0 && b <= 255)) {
    return Buffer.from(value).toString("base64");
  }
  if (typeof value === "string" && Buffer.from(value, "base64").toString("base64") === value) return value;
  throw new BleError("CharacteristicInvalidDataFormat", JSON.stringify(value));
}

const PROPERTIES = ["read", "write", "writeWithoutResponse", "notify", "indicate"];
const WRITES_KEPT = 100;

export class Bluetooth {
  constructor(system) {
    this.system = system;
    this.on = true;
    this.devices = new Map(); // id → fake device
    this.scans = new Set(); // { uuids, listener }
    this.monitors = new Set(); // { device, service, characteristic, listener }
    this.stateListeners = new Set();
    this.dropListeners = new Set(); // { id, listener }
    this.added = 0;
    this.lastState = this.state;
  }

  // ---- what an app can see -------------------------------------------------

  // iOS asks when an app first opens Bluetooth. On Android the app asks itself,
  // through PermissionsAndroid.
  open() {
    if (this.system.os !== "android") this.system.request("bluetooth");
  }

  get state() {
    const permission = this.system.permissions.get("bluetooth");
    if (this.system.os !== "android" && permission !== "granted") {
      return permission ? "Unauthorized" : "Unknown";
    }
    return this.on ? "PoweredOn" : "PoweredOff";
  }

  stateChanged() {
    const state = this.state;
    if (state === this.lastState) return;
    this.lastState = state;
    for (const listener of [...this.stateListeners]) this.system.call(listener, state);
  }

  // Why the radio cannot be used now, or null.
  get problem() {
    if (this.state === "Unknown") return new BleError("BluetoothInUnknownState");
    if (this.system.permissions.get("bluetooth") !== "granted") return new BleError("BluetoothUnauthorized");
    return this.on ? null : new BleError("BluetoothPoweredOff");
  }

  check() {
    const problem = this.problem;
    if (problem) throw problem;
  }

  scan(uuids, listener) {
    const scan = { uuids: uuids?.length ? uuids.map(fullUUID) : null, listener };
    this.scans.add(scan);
    queueMicrotask(() => {
      if (!this.scans.has(scan)) return;
      const problem = this.problem;
      if (problem) {
        this.scans.delete(scan);
        this.system.call(listener, problem, null);
        return;
      }
      for (const device of [...this.devices.values()]) this.advertise(device, [scan]);
    });
    return scan;
  }

  // A connected device stops advertising, so scans do not see it.
  advertise(device, scans = [...this.scans]) {
    if (device.connected || this.problem) return;
    for (const scan of scans) {
      const wanted = !scan.uuids || scan.uuids.some((uuid) => device.serviceUUIDs.includes(uuid));
      if (wanted && this.scans.has(scan)) this.system.call(scan.listener, null, device.id);
    }
  }

  get(id) {
    const device = this.devices.get(id);
    if (!device) throw new BleError("DeviceNotFound", id);
    return device;
  }

  connected(id) {
    this.check();
    const device = this.get(id);
    if (!device.connected) throw new BleError("DeviceNotConnected", id);
    return device;
  }

  connect(id) {
    this.check();
    const device = this.get(id);
    if (device.connected) throw new BleError("DeviceAlreadyConnected", id);
    if (!device.connectable) throw new BleError("DeviceConnectionFailed", id);
    device.connected = true;
  }

  // `error` is null when the app asked for it.
  drop(device, error = null) {
    if (!device.connected) return;
    device.connected = false;
    device.discovered = false;
    for (const monitor of [...this.monitors]) {
      if (monitor.device === device) this.stopMonitor(monitor, new BleError("DeviceDisconnected", device.id));
    }
    for (const { id, listener } of [...this.dropListeners]) {
      if (id === device.id) this.system.call(listener, error, id);
    }
  }

  service(id, uuid) {
    const device = this.connected(id);
    if (!device.discovered) throw new BleError("ServicesNotDiscovered", id);
    const service = device.services.get(fullUUID(uuid));
    if (!service) throw new BleError("ServiceNotFound", uuid);
    return service;
  }

  characteristic(id, service, uuid) {
    const found = this.service(id, service).get(fullUUID(uuid));
    if (!found) throw new BleError("CharacteristicNotFound", uuid);
    return found;
  }

  read(id, service, uuid) {
    const characteristic = this.characteristic(id, service, uuid);
    if (!characteristic.properties.has("read")) throw new BleError("CharacteristicReadFailed", uuid);
    return characteristic;
  }

  write(id, service, uuid, value, property) {
    const characteristic = this.characteristic(id, service, uuid);
    if (!characteristic.properties.has(property)) throw new BleError("CharacteristicWriteFailed", uuid);
    if (typeof value !== "string") throw new BleError("CharacteristicInvalidDataFormat", JSON.stringify(value));
    characteristic.value = toBase64(value);
    const { writes } = this.get(id);
    writes.push({ service: fullUUID(service), characteristic: fullUUID(uuid), value });
    if (writes.length > WRITES_KEPT) writes.shift();
    return characteristic;
  }

  monitor(id, service, uuid, listener) {
    const characteristic = this.characteristic(id, service, uuid);
    if (!characteristic.properties.has("notify") && !characteristic.properties.has("indicate")) {
      throw new BleError("CharacteristicNotifyChangeFailed", uuid);
    }
    const monitor = { device: this.get(id), service: fullUUID(service), characteristic, listener };
    this.monitors.add(monitor);
    return monitor;
  }

  stopMonitor(monitor, error) {
    if (this.monitors.delete(monitor)) this.system.call(monitor.listener, error);
  }

  // ---- what the driver of the session can do -------------------------------

  control({ action, ...options }) {
    if (action === "add") return this.add(options.device);
    if (action === "power") {
      if (typeof options.on !== "boolean") throw new Error("power needs on: true or false");
      return this.power(options.on);
    }
    if (!["remove", "disconnect", "send"].includes(action)) {
      throw new Error("action must be add, remove, disconnect, send or power");
    }
    const device = this.devices.get(options.device);
    if (!device) throw new Error("no such device: " + options.device);
    if (action === "send") return this.send(device, options);
    if (action === "disconnect" && !device.connected) throw new Error(device.id + " is not connected");
    this.drop(device, new BleError("DeviceDisconnected", device.id));
    if (action === "remove") this.devices.delete(device.id);
    else this.advertise(device);
    return {};
  }

  add(given) {
    if (typeof given !== "object" || given === null) throw new Error("add needs a device");
    const id = given.id ?? `fake-${++this.added}`;
    if (typeof id !== "string" || !id) throw new Error("a device id is a non-empty string");
    if (this.devices.has(id)) throw new Error("there is already a device " + id);

    const services = new Map();
    for (const [uuid, characteristics] of Object.entries(given.services ?? {})) {
      const service = new Map();
      for (const [name, { properties = ["read", "write", "notify"], value } = {}] of Object.entries(characteristics)) {
        const unknown = properties.find((p) => !PROPERTIES.includes(p));
        if (unknown) throw new Error(`unknown property ${unknown}: use ${PROPERTIES.join(", ")}`);
        service.set(fullUUID(name), { uuid: fullUUID(name), properties: new Set(properties), value: toBase64(value) });
      }
      services.set(fullUUID(uuid), service);
    }
    const device = {
      id,
      name: given.name ?? null,
      rssi: given.rssi ?? -60,
      mtu: 23,
      manufacturerData: toBase64(given.manufacturerData),
      connectable: given.connectable ?? true,
      serviceUUIDs: given.serviceUUIDs?.map(fullUUID) ?? [...services.keys()],
      services,
      connected: false,
      discovered: false,
      writes: [],
    };
    this.devices.set(id, device);
    this.advertise(device);
    return { device: id };
  }

  // Change a value and notify the app if it is listening.
  send(device, { service, characteristic, value }) {
    const target = device.services.get(fullUUID(service))?.get(fullUUID(characteristic));
    if (!target) throw new Error(`${device.id} has no characteristic ${characteristic} in service ${service}`);
    target.value = toBase64(value);
    const listening = [...this.monitors].filter((m) => m.device === device && m.characteristic === target);
    for (const monitor of listening) this.system.call(monitor.listener, null);
    return { delivered: listening.length };
  }

  power(on) {
    if (on === this.on) return {};
    this.on = on;
    if (!on) {
      const off = () => new BleError("BluetoothPoweredOff");
      for (const scan of [...this.scans]) {
        this.scans.delete(scan);
        this.system.call(scan.listener, off(), null);
      }
      for (const device of this.devices.values()) this.drop(device, off());
    }
    this.stateChanged();
    return {};
  }

  status() {
    return {
      state: this.state,
      scanning: this.scans.size > 0,
      devices: [...this.devices.values()].map((device) => ({
        id: device.id,
        name: device.name,
        connected: device.connected,
        listening: [...this.monitors]
          .filter((m) => m.device === device)
          .map((m) => ({ service: m.service, characteristic: m.characteristic.uuid })),
        writes: device.writes,
      })),
    };
  }

  close() {
    for (const set of [this.scans, this.monitors, this.stateListeners, this.dropListeners]) set.clear();
    this.devices.clear();
  }
}
