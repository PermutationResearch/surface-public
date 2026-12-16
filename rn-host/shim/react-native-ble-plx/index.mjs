// A stand-in for `react-native-ble-plx`, on the simulated radio in
// src/bluetooth.mjs. It covers the central role: state, scan, connect,
// discover, read, write and monitor. Each screen gets its own copy.
import { BleError, fullUUID } from "../../src/bluetooth.mjs";
import { systemOf } from "../../src/system.mjs";

export { BleError, BleErrorCode, fullUUID } from "../../src/bluetooth.mjs";

const system = systemOf(import.meta.url);
const radio = system.bluetooth;

export const State = {
  Unknown: "Unknown",
  Resetting: "Resetting",
  Unsupported: "Unsupported",
  Unauthorized: "Unauthorized",
  PoweredOff: "PoweredOff",
  PoweredOn: "PoweredOn",
};
export const LogLevel = { None: "None", Verbose: "Verbose", Debug: "Debug", Info: "Info", Warning: "Warning", Error: "Error" };
export const ConnectionPriority = { Balanced: 0, High: 1, LowPower: 2 };
export const ScanMode = { Opportunistic: -1, LowPower: 0, Balanced: 1, LowLatency: 2 };
export const ScanCallbackType = { AllMatches: 1, FirstMatch: 2, MatchLost: 4 };

export class BleManager {
  #live = true;
  #scan = null;
  #logLevel = LogLevel.None;
  #cleanups = new Set(); // stop everything this manager started
  #transactions = new Map(); // transaction id → cancel

  constructor() {
    radio.open();
  }

  // Run an operation now and hand back a promise, as the native library does.
  async #do(work) {
    if (!this.#live) throw new BleError("BluetoothManagerDestroyed");
    return work();
  }

  // A subscription that ends when removed or when the manager is destroyed.
  #subscribe(stop) {
    const remove = () => {
      if (this.#cleanups.delete(remove)) stop();
    };
    this.#cleanups.add(remove);
    return { remove };
  }

  #listen(set, entry) {
    set.add(entry);
    return this.#subscribe(() => set.delete(entry));
  }

  #device = (id) => new Device(radio.get(id), this);
  #characteristic = (id, service, found) => new Characteristic(id, fullUUID(service), found, this);

  destroy() {
    return this.#do(() => {
      for (const remove of [...this.#cleanups]) remove();
      this.#scan = null;
      this.#live = false;
    });
  }

  setLogLevel = (level) => this.#do(() => (this.#logLevel = level));
  logLevel = () => this.#do(() => this.#logLevel);
  state = () => this.#do(() => radio.state);

  cancelTransaction(id) {
    return this.#do(() => this.#transactions.get(id)?.());
  }

  onStateChange(listener, emitCurrentState = false) {
    const entry = (state) => listener(state);
    const subscription = this.#listen(radio.stateListeners, entry);
    if (emitCurrentState) {
      queueMicrotask(() => {
        if (radio.stateListeners.has(entry)) system.call(entry, radio.state);
      });
    }
    return subscription;
  }

  startDeviceScan(uuids, _options, listener) {
    return this.#do(() => {
      this.#scan?.remove();
      const scan = radio.scan(uuids, (error, id) => listener(error, id ? this.#device(id) : null));
      this.#scan = this.#subscribe(() => radio.scans.delete(scan));
    });
  }

  stopDeviceScan() {
    return this.#do(() => {
      this.#scan?.remove();
      this.#scan = null;
    });
  }

  devices = (ids) => this.#do(() => ids.filter((id) => radio.devices.has(id)).map(this.#device));

  connectedDevices(services) {
    return this.#do(() => {
      const wanted = services.map(fullUUID);
      const found = [...radio.devices.values()].filter((d) => d.connected && wanted.some((uuid) => d.services.has(uuid)));
      return found.map((d) => this.#device(d.id));
    });
  }

  connectToDevice(id, _options) {
    return this.#do(() => {
      radio.connect(id);
      return this.#device(id);
    });
  }

  cancelDeviceConnection(id) {
    return this.#do(() => {
      const device = radio.connected(id);
      radio.drop(device);
      radio.advertise(device);
      return this.#device(id);
    });
  }

  onDeviceDisconnected(id, listener) {
    return this.#listen(radio.dropListeners, { id, listener: (error) => listener(error, this.#device(id)) });
  }

  isDeviceConnected = (id) => this.#do(() => radio.devices.get(id)?.connected ?? false);

  readRSSIForDevice(id, _transaction) {
    return this.#do(() => this.#device(radio.connected(id).id));
  }

  requestMTUForDevice(id, mtu, _transaction) {
    return this.#do(() => {
      radio.connected(id).mtu = Math.min(Math.max(mtu, 23), 517);
      return this.#device(id);
    });
  }

  requestConnectionPriorityForDevice(id, _priority, _transaction) {
    return this.#do(() => this.#device(radio.connected(id).id));
  }

  discoverAllServicesAndCharacteristicsForDevice(id, _transaction) {
    return this.#do(() => {
      radio.connected(id).discovered = true;
      return this.#device(id);
    });
  }

  servicesForDevice(id) {
    return this.#do(() => {
      const device = radio.connected(id);
      if (!device.discovered) throw new BleError("ServicesNotDiscovered", id);
      return [...device.services.keys()].map((uuid) => new Service(id, uuid, this));
    });
  }

  characteristicsForDevice(id, service) {
    return this.#do(() => [...radio.service(id, service).values()].map((c) => this.#characteristic(id, service, c)));
  }

  readCharacteristicForDevice(id, service, uuid, _transaction) {
    return this.#do(() => this.#characteristic(id, service, radio.read(id, service, uuid)));
  }

  writeCharacteristicWithResponseForDevice(id, service, uuid, value, _transaction) {
    return this.#do(() => this.#characteristic(id, service, radio.write(id, service, uuid, value, "write")));
  }

  writeCharacteristicWithoutResponseForDevice(id, service, uuid, value, _transaction) {
    return this.#do(() => this.#characteristic(id, service, radio.write(id, service, uuid, value, "writeWithoutResponse")));
  }

  monitorCharacteristicForDevice(id, service, uuid, listener, transaction) {
    let monitor;
    try {
      if (!this.#live) throw new BleError("BluetoothManagerDestroyed");
      monitor = radio.monitor(id, service, uuid, (error) =>
        error ? listener(error, null) : listener(null, this.#characteristic(id, service, monitor.characteristic)),
      );
    } catch (error) {
      queueMicrotask(() => system.call(listener, error, null));
      return { remove() {} };
    }
    const subscription = this.#subscribe(() => radio.monitors.delete(monitor));
    if (transaction != null) {
      this.#transactions.get(transaction)?.();
      this.#transactions.set(transaction, () => {
        this.#transactions.delete(transaction);
        radio.stopMonitor(monitor, new BleError("OperationCancelled"));
      });
    }
    return subscription;
  }
}

// Set fields an app can read and print; keep the manager out of sight so that
// JSON.stringify(device) works.
function fill(target, fields, manager) {
  Object.assign(target, fields);
  Object.defineProperty(target, "manager", { value: manager });
}

export class Device {
  constructor(device, manager) {
    fill(this, {
      id: device.id,
      name: device.name,
      localName: device.name,
      rssi: device.rssi,
      mtu: device.mtu,
      manufacturerData: device.manufacturerData,
      rawScanRecord: null,
      serviceData: null,
      serviceUUIDs: device.serviceUUIDs,
      txPowerLevel: null,
      solicitedServiceUUIDs: null,
      isConnectable: device.connectable,
      overflowServiceUUIDs: null,
    }, manager);
  }

  connect = (options) => this.manager.connectToDevice(this.id, options);
  cancelConnection = () => this.manager.cancelDeviceConnection(this.id);
  isConnected = () => this.manager.isDeviceConnected(this.id);
  onDisconnected = (listener) => this.manager.onDeviceDisconnected(this.id, listener);
  readRSSI = (tx) => this.manager.readRSSIForDevice(this.id, tx);
  requestMTU = (mtu, tx) => this.manager.requestMTUForDevice(this.id, mtu, tx);
  requestConnectionPriority = (priority, tx) => this.manager.requestConnectionPriorityForDevice(this.id, priority, tx);
  discoverAllServicesAndCharacteristics = (tx) => this.manager.discoverAllServicesAndCharacteristicsForDevice(this.id, tx);
  services = () => this.manager.servicesForDevice(this.id);
  characteristicsForService = (service) => this.manager.characteristicsForDevice(this.id, service);
  readCharacteristicForService = (service, uuid, tx) => this.manager.readCharacteristicForDevice(this.id, service, uuid, tx);
  writeCharacteristicWithResponseForService = (service, uuid, value, tx) =>
    this.manager.writeCharacteristicWithResponseForDevice(this.id, service, uuid, value, tx);
  writeCharacteristicWithoutResponseForService = (service, uuid, value, tx) =>
    this.manager.writeCharacteristicWithoutResponseForDevice(this.id, service, uuid, value, tx);
  monitorCharacteristicForService = (service, uuid, listener, tx) =>
    this.manager.monitorCharacteristicForDevice(this.id, service, uuid, listener, tx);
}

export class Service {
  constructor(deviceID, uuid, manager) {
    fill(this, { id: `${deviceID}/${uuid}`, uuid, deviceID, isPrimary: true }, manager);
  }

  characteristics = () => this.manager.characteristicsForDevice(this.deviceID, this.uuid);
  readCharacteristic = (uuid, tx) => this.manager.readCharacteristicForDevice(this.deviceID, this.uuid, uuid, tx);
  writeCharacteristicWithResponse = (uuid, value, tx) =>
    this.manager.writeCharacteristicWithResponseForDevice(this.deviceID, this.uuid, uuid, value, tx);
  writeCharacteristicWithoutResponse = (uuid, value, tx) =>
    this.manager.writeCharacteristicWithoutResponseForDevice(this.deviceID, this.uuid, uuid, value, tx);
  monitorCharacteristic = (uuid, listener, tx) =>
    this.manager.monitorCharacteristicForDevice(this.deviceID, this.uuid, uuid, listener, tx);
}

export class Characteristic {
  constructor(deviceID, serviceUUID, characteristic, manager) {
    const { uuid, properties, value } = characteristic;
    fill(this, {
      id: `${deviceID}/${serviceUUID}/${uuid}`,
      uuid,
      serviceID: `${deviceID}/${serviceUUID}`,
      serviceUUID,
      deviceID,
      isReadable: properties.has("read"),
      isWritableWithResponse: properties.has("write"),
      isWritableWithoutResponse: properties.has("writeWithoutResponse"),
      isNotifiable: properties.has("notify"),
      isNotifying: [...radio.monitors].some((m) => m.characteristic === characteristic),
      isIndicatable: properties.has("indicate"),
      value,
    }, manager);
  }

  read = (tx) => this.manager.readCharacteristicForDevice(this.deviceID, this.serviceUUID, this.uuid, tx);
  writeWithResponse = (value, tx) =>
    this.manager.writeCharacteristicWithResponseForDevice(this.deviceID, this.serviceUUID, this.uuid, value, tx);
  writeWithoutResponse = (value, tx) =>
    this.manager.writeCharacteristicWithoutResponseForDevice(this.deviceID, this.serviceUUID, this.uuid, value, tx);
  monitor = (listener, tx) =>
    this.manager.monitorCharacteristicForDevice(this.deviceID, this.serviceUUID, this.uuid, listener, tx);
}

// The rest of the library's API. Calling one of these names it in the
// session's `missing` list and fails with a message that says so.
const NOT_SIMULATED = new Map([
  [BleManager, ["enable", "disable", "descriptorsForDevice", "readDescriptorForDevice", "writeDescriptorForDevice"]],
  [Device, ["descriptorsForService", "readDescriptorForService", "writeDescriptorForService"]],
  [Service, ["descriptorsForCharacteristic", "readDescriptorForCharacteristic", "writeDescriptorForCharacteristic"]],
  [Characteristic, ["descriptors", "readDescriptor", "writeDescriptor"]],
]);
for (const [owner, names] of NOT_SIMULATED) {
  for (const name of names) {
    owner.prototype[name] = async () => {
      system.missing.add(`${owner.name}.${name}`);
      throw new Error(`Surface does not simulate ${owner.name}.${name}`);
    };
  }
}
