// Exercises the missing-API ledger: a component the shim does not define,
// reached through the default import so the Proxy records it.
import RN from "react-native";
const { View, Text } = RN;
const LinearGradient = RN.LinearGradient; // undefined in the shim → recorded

function App() {
  return (
    <View>
      <LinearGradient colors={["#fff", "#000"]}>
        <Text>Gradient</Text>
      </LinearGradient>
    </View>
  );
}

RN.AppRegistry.registerComponent("Unknown", () => App);
