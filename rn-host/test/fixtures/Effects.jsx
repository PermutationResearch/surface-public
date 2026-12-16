import React, { useEffect, useState } from "react";
import { AppRegistry, Text, View } from "react-native";

// `globalThis.effectsMounted` lets a test see the cleanup run.
function Effects() {
  const [status, setStatus] = useState("loading");
  const [timer, setTimer] = useState("waiting");
  useEffect(() => {
    globalThis.effectsMounted = true;
    setStatus("loaded");
    const handle = setTimeout(() => setTimer("fired"), 20);
    return () => {
      globalThis.effectsMounted = false;
      clearTimeout(handle);
    };
  }, []);
  return (
    <View>
      <Text>{status}</Text>
      <Text>{timer}</Text>
    </View>
  );
}
AppRegistry.registerComponent("Effects", () => Effects);
