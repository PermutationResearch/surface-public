import React, { useState } from "react";
import { AppRegistry, Button, Pressable, Text, TextInput, View } from "react-native";

const styles = [{ color: "#111111" }, [{ fontSize: 20 }, null, [{ flexGrow: 1 }]]];

function Controls() {
  const [log, setLog] = useState("none");
  const [name, setName] = useState("Ada");
  return (
    <View>
      <Text style={styles}>{log}</Text>
      <Pressable testID="save-button" onPress={() => setLog("saved")}>
        <Text>Save</Text>
      </Pressable>
      <Button title="Delete" disabled onPress={() => setLog("deleted")} />
      <TextInput testID="name" value={name} onChangeText={setName} />
      <TextInput testID="locked" editable={false} value="fixed" onChangeText={setLog} />
      <TextInput testID="note" defaultValue="draft" onChangeText={setLog} />
    </View>
  );
}
AppRegistry.registerComponent("Controls", () => Controls);
