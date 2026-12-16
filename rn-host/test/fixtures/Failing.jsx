import React from "react";
import { AppRegistry, Button, View } from "react-native";

function Failing() {
  return (
    <View>
      <Button title="Await" onPress={async () => { await null; throw new Error("network down"); }} />
      <Button title="Timer" onPress={() => { setTimeout(() => { throw new Error("late bug"); }, 0); }} />
      <Button title="Promise" onPress={() => { Promise.reject(new Error("nobody waits")); }} />
    </View>
  );
}

AppRegistry.registerComponent("Failing", () => Failing);
