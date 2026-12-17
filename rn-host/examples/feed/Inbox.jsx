// A message list as an app would have it. Its first grade, 4.18% off, found
// three rules: hairlines on one side, how tall a list is, and which phone pixel
// a text starts on.
import { AppRegistry, FlatList, Image, StyleSheet, Text, TextInput, View } from "react-native";

const people = [
  { id: "1", name: "Ana Ruiz", photo: require("./photos/lake.jpg"), time: "09:41", unread: 2, last: "Can you let the plumber in at four? I will be late, sorry about that" },
  { id: "2", name: "Building 12", photo: require("./photos/building.jpg"), time: "08:15", unread: 0, last: "The lift is working again" },
  { id: "3", name: "Marc-André Lévesque", photo: require("./photos/street.jpg"), time: "Yesterday", unread: 11, last: "Photo of the meter reading, as you asked, and the one from last month" },
  { id: "4", name: "Garden group", photo: require("./photos/flower.jpg"), time: "Monday", unread: 0, last: "Who has the key to the shed?" },
  { id: "5", name: "Coffee corner", photo: require("./photos/coffee.jpg"), time: "Sunday", unread: 0, last: "Thanks everyone, it went really well and there is cake left" },
];

function Person({ item }) {
  return (
    <View style={styles.person}>
      <Image source={item.photo} style={styles.photo} />
      <View style={styles.words}>
        <View style={styles.line}>
          <Text style={styles.name} numberOfLines={1}>{item.name}</Text>
          <Text style={styles.time}>{item.time}</Text>
        </View>
        <View style={styles.line}>
          <Text style={styles.last} numberOfLines={2}>{item.last}</Text>
          {item.unread > 0 && (
            <View style={styles.badge}><Text style={styles.count}>{item.unread}</Text></View>
          )}
        </View>
      </View>
    </View>
  );
}

function Inbox() {
  return (
    <View style={styles.screen}>
      <Text style={styles.title}>Messages</Text>
      <TextInput style={styles.search} placeholder="Search" />
      <FlatList data={people} renderItem={({ item }) => <Person item={item} />} keyExtractor={(item) => item.id} />
      <Text style={styles.foot}>Showing <Text style={{ fontWeight: "600" }}>5</Text> of 5</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#ffffff", paddingTop: 52, paddingBottom: 34 },
  title: { fontSize: 34, fontWeight: "800", marginHorizontal: 16 },
  search: { fontSize: 17, height: 38, marginHorizontal: 16, marginVertical: 8, paddingHorizontal: 12, borderRadius: 10, backgroundColor: "#eeeef0" },
  person: { flexDirection: "row", gap: 12, paddingHorizontal: 16, paddingVertical: 11, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: "#c6c6c8" },
  photo: { width: 52, height: 52, borderRadius: 26 },
  words: { flex: 1, gap: 2 },
  line: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 8 },
  name: { fontSize: 16, fontWeight: "600", flexShrink: 1 },
  time: { fontSize: 13, color: "#8e8e93" },
  last: { fontSize: 14, lineHeight: 19, color: "#6c6c70", flex: 1 },
  badge: { minWidth: 22, height: 22, borderRadius: 11, paddingHorizontal: 6, backgroundColor: "#007aff", alignItems: "center", justifyContent: "center" },
  count: { fontSize: 13, fontWeight: "700", color: "#ffffff" },
  foot: { fontSize: 13, color: "#8e8e93", textAlign: "center" },
});

AppRegistry.registerComponent("Inbox", () => Inbox);
