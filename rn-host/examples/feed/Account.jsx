// An ordinary account form, written before the rules it checks were worked out
// on Parts.jsx and not used to work them out.
import { useState } from "react";
import { AppRegistry, Button, SafeAreaView, StyleSheet, Switch, Text, TextInput, View } from "react-native";

function Row({ title, note, value, onChange }) {
  return (
    <View style={styles.row}>
      <View style={styles.words}>
        <Text style={styles.name}>{title}</Text>
        <Text style={styles.note} numberOfLines={1}>{note}</Text>
      </View>
      <Switch value={value} onValueChange={onChange} accessibilityLabel={title} />
    </View>
  );
}

function Account() {
  const [mail, setMail] = useState(true);
  const [quiet, setQuiet] = useState(false);
  const [name, setName] = useState("Ana Ruiz");
  return (
    <SafeAreaView style={styles.screen}>
      <View style={styles.top}>
        <Text style={styles.title}>Account</Text>
        <Text style={styles.version}>Version 4.2</Text>
      </View>
      <Text>This line has no style of its own.</Text>
      <View style={styles.card}>
        <TextInput style={styles.field} value={name} onChangeText={setName} placeholder="Name" />
        <TextInput style={styles.field} placeholder="Phone number" />
      </View>
      <View style={styles.card}>
        <Row title="Email me" note="A weekly summary of what your neighbours posted and what you missed" value={mail} onChange={setMail} />
        <Row title="Quiet hours" note="From ten to seven" value={quiet} onChange={setQuiet} />
      </View>
      <Text style={styles.small}>
        Changes are saved as you make them. They reach your other devices the next time those are online, which can take a day.
      </Text>
      <View style={styles.badge}>
        <Text style={styles.badgeText}>A long label held to a width it does not fit in</Text>
      </View>
      <View style={styles.buttons}>
        <Button title="Sign out" onPress={() => {}} />
        <Button title="Delete account" color="#ff383c" onPress={() => {}} />
      </View>
      <Text style={styles.faded}>Last signed in on Tuesday</Text>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#f2f2f7" },
  top: { flexDirection: "row", alignItems: "flex-end", justifyContent: "space-between", paddingHorizontal: 16, paddingVertical: 10 },
  title: { fontSize: 32, fontWeight: "700" },
  version: { fontSize: 13, color: "#8e8e93", textAlign: "right", width: 120, lineHeight: 26 },
  card: { backgroundColor: "#ffffff", borderRadius: 12, marginHorizontal: 16, marginTop: 14, paddingHorizontal: 14 },
  field: { fontSize: 17, height: 46 },
  row: { flexDirection: "row", alignItems: "center", minHeight: 60, gap: 12 },
  words: { flex: 1 },
  name: { fontSize: 16 },
  note: { fontSize: 13, color: "#6c6c70", lineHeight: 18 },
  small: { fontSize: 13, lineHeight: 19, color: "#6c6c70", marginHorizontal: 30, marginTop: 10 },
  badge: { alignSelf: "center", maxWidth: 180, backgroundColor: "#d1e7ff", borderRadius: 8, padding: 8, marginTop: 16 },
  badgeText: { fontSize: 14, textAlign: "center" },
  buttons: { flexDirection: "row", justifyContent: "center", gap: 24, marginTop: 14 },
  faded: { fontSize: 15, opacity: 0.4, textAlign: "center", marginTop: 12 },
});

AppRegistry.registerComponent("Account", () => Account);
