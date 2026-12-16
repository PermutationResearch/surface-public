import React, { useState } from "react";
import { AppRegistry, Button, Text, View } from "react-native";

function Reorder() {
  const [rows, setRows] = useState(["a", "b", "c"]);
  return (
    <View>
      <View>{rows.map((row) => <Text key={row}>{row}</Text>)}</View>
      <Button title="Reverse" onPress={() => setRows([...rows].reverse())} />
      <Button title="Rotate" onPress={() => setRows([...rows.slice(1), rows[0]])} />
    </View>
  );
}
AppRegistry.registerComponent("Reorder", () => Reorder);
