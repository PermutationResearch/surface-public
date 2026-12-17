import { AppRegistry, StyleSheet, Text, View } from "react-native";

const styles = StyleSheet.create({
  ring: {
    width: 60,
    height: 60,
    borderRadius: 30,
    borderWidth: 2,
    borderColor: "#d6249f",
    overflow: "hidden",
  },
  name: { fontWeight: "600", textAlign: "center" },
});

function Styled() {
  return (
    <View>
      <View style={styles.ring} />
      <Text style={styles.name}>maya</Text>
    </View>
  );
}

AppRegistry.registerComponent("Styled", () => Styled);
