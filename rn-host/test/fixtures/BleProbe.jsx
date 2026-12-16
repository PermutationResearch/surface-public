// Hands the Bluetooth API to the tests, as this screen's own code sees it.
import React from "react";
import RN, { AppRegistry, Button, PermissionsAndroid, Platform, View } from "react-native";
import * as ble from "react-native-ble-plx";

globalThis.probe = { RN, Platform, PermissionsAndroid, ble };

AppRegistry.registerComponent("Probe", () => () => (
  <View>
    <Button title="App button" onPress={() => {}} />
  </View>
));
