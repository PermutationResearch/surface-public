// An ordinary Bluetooth screen: ask for permission, scan for heart-rate
// straps, connect to one and show its readings. Nothing here knows about
// Surface; on a phone it would talk to real hardware.
import { useEffect, useState } from "react";
import { AppRegistry, Button, PermissionsAndroid, Platform, StyleSheet, Text, View } from "react-native";
import { BleManager } from "react-native-ble-plx";

const HEART_RATE = "180D";
const MEASUREMENT = "2A37";
const CONTROL_POINT = "2A39";

const manager = new BleManager();

async function mayUseBluetooth() {
  if (Platform.OS !== "android") return true; // iOS asks by itself
  const { BLUETOOTH_SCAN, BLUETOOTH_CONNECT } = PermissionsAndroid.PERMISSIONS;
  const answers = await PermissionsAndroid.requestMultiple([BLUETOOTH_SCAN, BLUETOOTH_CONNECT]);
  return Object.values(answers).every((answer) => answer === PermissionsAndroid.RESULTS.GRANTED);
}

function HeartRate() {
  const [radio, setRadio] = useState("Unknown");
  const [status, setStatus] = useState("Not connected");
  const [found, setFound] = useState([]);
  const [strap, setStrap] = useState(null);
  const [rate, setRate] = useState(null);

  useEffect(() => {
    const subscription = manager.onStateChange(setRadio, true);
    return () => subscription.remove();
  }, []);

  async function scan() {
    if (!(await mayUseBluetooth())) return setStatus("Bluetooth is not allowed");
    setFound([]);
    setStatus("Scanning");
    manager.startDeviceScan([HEART_RATE], null, (error, device) => {
      if (error) return setStatus(error.message);
      setFound((list) => [...list.filter((d) => d.id !== device.id), device]);
    });
  }

  async function connect(device) {
    manager.stopDeviceScan();
    try {
      await device.connect();
      await device.discoverAllServicesAndCharacteristics();
    } catch (error) {
      return setStatus(error.message);
    }
    device.onDisconnected(() => {
      setStrap(null);
      setRate(null);
      setStatus("Connection lost");
    });
    device.monitorCharacteristicForService(HEART_RATE, MEASUREMENT, (error, characteristic) => {
      if (error) return;
      setRate(atob(characteristic.value).charCodeAt(1));
    });
    setFound([]);
    setStrap(device);
    setStatus("Connected to " + device.name);
  }

  const reset = () => strap.writeCharacteristicWithResponseForService(HEART_RATE, CONTROL_POINT, btoa("\x01"));

  return (
    <View style={styles.screen}>
      <Text style={styles.heading}>Heart rate</Text>
      <Text>{"Bluetooth: " + radio}</Text>
      <Text testID="status">{status}</Text>
      <Text testID="rate" style={styles.rate}>{rate == null ? "--" : rate + " bpm"}</Text>
      {strap ? <Button title="Reset energy" onPress={reset} /> : <Button title="Scan" onPress={scan} />}
      {found.map((device) => (
        <Button key={device.id} title={"Connect " + device.name} onPress={() => connect(device)} />
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, padding: 16, gap: 10, backgroundColor: "#f7f7f9" },
  heading: { fontSize: 22, color: "#191a1d" },
  rate: { fontSize: 40, color: "#b3261e", alignSelf: "center", paddingVertical: 24 },
});

AppRegistry.registerComponent("HeartRate", () => HeartRate);
