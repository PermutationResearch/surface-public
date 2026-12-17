// A booking page, written last, as a screen no drawing rule was worked out on.
// It first needed TouchableOpacity and contentContainerStyle, which the host
// lacked. Nothing about the drawing was changed after its first grade.
import { useState } from "react";
import { AppRegistry, Button, Image, SafeAreaView, ScrollView, StyleSheet, Switch, Text, TextInput, TouchableOpacity, View } from "react-native";

const times = ["10:00", "11:30", "14:00", "16:30"];
const costs = [["Two nights", "$318.00"], ["Cleaning", "$45.00"], ["Taxes and fees", "$54.36"]];

function Booking() {
  const [time, setTime] = useState("14:00");
  const [pets, setPets] = useState(false);
  return (
    <SafeAreaView style={styles.screen}>
      <ScrollView contentContainerStyle={styles.page}>
        <View style={styles.hero}>
          <Image source={require("./photos/lake.jpg")} style={styles.photo} />
          <View style={styles.tag}><Text style={styles.tagText}>Guest favourite</Text></View>
        </View>
        <Text style={styles.title} numberOfLines={2}>Cabin by the lake with a dock, a wood stove and room for six people and a dog</Text>
        <Text style={styles.muted}>Saint-Donat · 4.9 from 212 stays</Text>
        <View style={styles.times}>
          {times.map((each) => (
            <TouchableOpacity key={each} onPress={() => setTime(each)} style={[styles.time, each === time && styles.picked]}>
              <Text style={[styles.timeText, each === time && styles.pickedText]}>{each}</Text>
            </TouchableOpacity>
          ))}
        </View>
        <View style={styles.row}>
          <Text style={styles.label}>Bringing a pet</Text>
          <Switch value={pets} onValueChange={setPets} />
        </View>
        <TextInput style={styles.note} placeholder="A note for the host" />
        <View style={styles.bill}>
          {costs.map(([what, cost]) => (
            <View key={what} style={styles.cost}>
              <Text style={styles.costText}>{what}</Text>
              <Text style={styles.costText}>{cost}</Text>
            </View>
          ))}
          <View style={[styles.cost, styles.total]}>
            <Text style={styles.totalText}>Total</Text>
            <Text style={styles.totalText}>$417.36</Text>
          </View>
        </View>
        <Text style={styles.small}>Free to cancel until Friday at noon. After that the first night is charged.</Text>
        <Button title="Book the cabin" onPress={() => {}} />
      </ScrollView>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#faf8f5" },
  page: { padding: 18, gap: 12 },
  hero: { borderRadius: 14 },
  photo: { width: "100%", height: 170, borderRadius: 14 },
  tag: { position: "absolute", top: 10, left: 10, backgroundColor: "#ffffff", borderRadius: 12, paddingHorizontal: 10, paddingVertical: 5, opacity: 0.9 },
  tagText: { fontSize: 12, fontWeight: "600", color: "#222222" },
  title: { fontSize: 22, fontWeight: "700", lineHeight: 27, color: "#1d1a16" },
  muted: { fontSize: 14, color: "#7a736a" },
  times: { flexDirection: "row", gap: 8 },
  time: { flex: 1, alignItems: "center", paddingVertical: 9, borderRadius: 9, borderWidth: 1, borderColor: "#d8d2c8" },
  picked: { backgroundColor: "#2f5d50", borderColor: "#2f5d50" },
  timeText: { fontSize: 15, color: "#1d1a16" },
  pickedText: { color: "#ffffff", fontWeight: "600" },
  row: { flexDirection: "row", justifyContent: "space-between", alignItems: "center" },
  label: { fontSize: 16, color: "#1d1a16" },
  note: { fontSize: 16, padding: 12, borderWidth: 1, borderColor: "#d8d2c8", borderRadius: 9, backgroundColor: "#ffffff" },
  bill: { gap: 7, paddingTop: 12, borderTopWidth: 1, borderColor: "#d8d2c8" },
  cost: { flexDirection: "row", justifyContent: "space-between" },
  costText: { fontSize: 15, color: "#4a443c" },
  total: { borderTopWidth: StyleSheet.hairlineWidth, borderColor: "#b8b0a4", paddingTop: 7 },
  totalText: { fontSize: 16, fontWeight: "700", color: "#1d1a16" },
  small: { fontSize: 12, lineHeight: 17, color: "#7a736a", textAlign: "center", paddingHorizontal: 20 },
});

AppRegistry.registerComponent("Booking", () => Booking);
