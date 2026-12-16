// An ordinary React Native screen, written the normal way: imports from
// "react-native", hooks, StyleSheet, a component rendered over a data array,
// a Button with an onPress handler. Nothing here knows about Surface.
import { useState } from "react";
import {
  AppRegistry,
  View,
  Text,
  Button,
  FlatList,
  StyleSheet,
} from "react-native";

function Ticket({ item }) {
  return (
    <View style={styles.row}>
      <Text style={styles.title}>{item.title}</Text>
      <Text style={styles.status}>{item.status}</Text>
    </View>
  );
}

function App() {
  const [count, setCount] = useState(3);
  const tickets = [
    { id: "1", title: "Lobby leak", status: "open" },
    { id: "2", title: "Elevator noise", status: "new" },
    { id: "3", title: "Gym door", status: "open" },
  ];
  return (
    <View style={styles.screen}>
      <Text style={styles.heading}>Tickets ({count})</Text>
      <FlatList
        data={tickets}
        keyExtractor={(t) => t.id}
        renderItem={({ item }) => <Ticket item={item} />}
      />
      <Button title="New request" onPress={() => setCount(count + 1)} />
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, padding: 16, gap: 10, backgroundColor: "#f7f7f9" },
  heading: { fontSize: 22, color: "#191a1d" },
  row: {
    flexDirection: "row",
    justifyContent: "space-between",
    padding: 12,
    gap: 8,
    backgroundColor: "#ffffff",
  },
  title: { fontSize: 16, color: "#191a1d" },
  status: { fontSize: 13, color: "#74757b" },
});

AppRegistry.registerComponent("Tickets", () => App);
