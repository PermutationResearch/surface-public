import React from "react";
import { AppRegistry, Text, View } from "react-native";

function Padding() {
  return (
    <View style={{ paddingHorizontal: 16, paddingTop: 8, paddingBottom: "10%" }}>
      <Text style={{ alignSelf: "flex-end", paddingLeft: 4, opacity: 0.5 }}>Hi</Text>
    </View>
  );
}

AppRegistry.registerComponent("Padding", () => Padding);
