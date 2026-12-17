// A code to type in, with a number pad up. It makes room for the keyboard the
// other way, by getting lower, and stands under a header it has to allow for.
import { useState } from "react";
import { AppRegistry, KeyboardAvoidingView, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";

function Signup() {
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  return (
    <View style={styles.screen}>
      <View style={styles.head}>
        <Text style={styles.step}>Step 2 of 3</Text>
      </View>
      <KeyboardAvoidingView behavior="height" keyboardVerticalOffset={95} style={styles.body}>
        <ScrollView style={styles.page} keyboardShouldPersistTaps="handled">
          <Text style={styles.title}>Enter the code</Text>
          <Text style={styles.lead}>We sent six numbers to the phone ending in 41. They work for ten minutes.</Text>
          <TextInput style={styles.code} value={code} onChangeText={setCode} placeholder="000000" keyboardType="number-pad" caretHidden autoFocus />
          <Pressable style={styles.again}><Text style={styles.link}>Send it again</Text></Pressable>
          <Text style={styles.label}>Your name</Text>
          <TextInput style={styles.name} value={name} onChangeText={setName} placeholder="As on your lease" />
          <Text style={styles.label}>Building</Text>
          <View style={styles.name}><Text style={styles.fixed}>12 Rue des Pins</Text></View>
        </ScrollView>
        <View style={styles.foot}>
          <Pressable style={styles.next}><Text style={styles.nextText}>Continue</Text></Pressable>
        </View>
      </KeyboardAvoidingView>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#ffffff" },
  head: { height: 95, justifyContent: "flex-end", alignItems: "center", paddingBottom: 13, backgroundColor: "#f5f2ec" },
  step: { fontSize: 15, fontWeight: "600", color: "#4d473c" },
  body: { flex: 1 },
  page: { flex: 1, paddingHorizontal: 20 },
  title: { fontSize: 28, fontWeight: "700", color: "#1c1a17", marginTop: 22 },
  lead: { fontSize: 16, lineHeight: 22, color: "#6a645a", marginTop: 8 },
  code: { height: 56, marginTop: 18, borderRadius: 12, borderWidth: 1, borderColor: "#cfc8bb", textAlign: "center", fontSize: 26, fontWeight: "600" },
  again: { alignSelf: "center", padding: 12 },
  link: { fontSize: 15, color: "#0a6ed1" },
  label: { fontSize: 13, fontWeight: "600", color: "#6a645a", marginTop: 12, marginBottom: 6 },
  name: { height: 46, borderRadius: 10, paddingHorizontal: 14, justifyContent: "center", backgroundColor: "#f4f2ee", fontSize: 16 },
  fixed: { fontSize: 16, color: "#1c1a17" },
  foot: { padding: 14, borderTopWidth: StyleSheet.hairlineWidth, borderColor: "#cfc8bb", backgroundColor: "#ffffff" },
  next: { height: 48, borderRadius: 12, alignItems: "center", justifyContent: "center", backgroundColor: "#2f5d50" },
  nextText: { fontSize: 17, fontWeight: "600", color: "#ffffff" },
});

AppRegistry.registerComponent("Signup", () => Signup);
