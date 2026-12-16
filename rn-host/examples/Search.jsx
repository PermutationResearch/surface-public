// A screen with a text field, to exercise typing: onChangeText updates state,
// which re-renders the echo line below.
import { useState } from "react";
import { AppRegistry, View, Text, TextInput, StyleSheet } from "react-native";

function App() {
  const [query, setQuery] = useState("");
  return (
    <View style={styles.screen}>
      <TextInput
        style={styles.input}
        placeholder="Search tickets"
        value={query}
        onChangeText={setQuery}
      />
      <Text style={styles.echo}>{query ? `Filter: ${query}` : "No filter"}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, padding: 16, gap: 12, backgroundColor: "#f7f7f9" },
  input: { backgroundColor: "#ffffff", padding: 12, fontSize: 16 },
  echo: { fontSize: 15, color: "#74757b" },
});

AppRegistry.registerComponent("Search", () => App);
