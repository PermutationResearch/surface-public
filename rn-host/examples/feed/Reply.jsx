// A message thread with the keyboard up, for what iOS does around a keyboard:
// what it covers, what makes room for it, and what a touch does meanwhile.
import { useState } from "react";
import { AppRegistry, KeyboardAvoidingView, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";

const thread = [
  ["Ana", "Is the lake house still free on the 14th?"],
  ["You", "It is. Two nights or three?"],
  ["Ana", "Three if we can, and we would bring the dog."],
  ["You", "The dog is welcome. I will hold it for you until Friday."],
  ["Ana", "Perfect. Do you need a deposit?"],
  ["You", "A third now and the rest when you arrive."],
  ["Ana", "Sent! What should we bring?"],
  ["You", "Towels and good boots. There is wood for the stove."],
];

function Reply() {
  const [likes, setLikes] = useState(0);
  const [sent, setSent] = useState(0);
  const [text, setText] = useState("");
  return (
    <KeyboardAvoidingView behavior="padding" style={styles.screen}>
      <View style={styles.head}><Text style={styles.title}>Ana Ruiz</Text></View>
      <ScrollView style={styles.thread}>
        <Pressable onPress={() => setLikes(likes + 1)} style={styles.like}>
          <Text style={styles.likeText}>Liked {likes} times</Text>
        </Pressable>
        {thread.map(([who, words], at) => (
          <View key={at} style={[styles.words, who === "You" && styles.mine]}>
            <Text style={[styles.text, who === "You" && styles.myText]}>{words}</Text>
          </View>
        ))}
      </ScrollView>
      <View style={styles.bar}>
        <TextInput style={styles.field} placeholder="Message" value={text} onChangeText={setText} caretHidden autoFocus />
        <Pressable onPress={() => setSent(sent + 1)} style={styles.send}>
          <Text style={styles.sendText}>Send {sent}</Text>
        </Pressable>
      </View>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#ffffff", paddingTop: 47 },
  head: { height: 48, alignItems: "center", justifyContent: "center", borderBottomWidth: 1, borderColor: "#e3e3e6" },
  title: { fontSize: 17, fontWeight: "600", color: "#111111" },
  thread: { flex: 1, paddingHorizontal: 12 },
  like: { alignSelf: "center", marginTop: 10, paddingVertical: 8, paddingHorizontal: 14, borderRadius: 9, backgroundColor: "#f0e9dd" },
  likeText: { fontSize: 14, color: "#4a3f2a" },
  words: { alignSelf: "flex-start", maxWidth: 270, marginTop: 8, paddingVertical: 9, paddingHorizontal: 13, borderRadius: 17, backgroundColor: "#eeeef0" },
  mine: { alignSelf: "flex-end", backgroundColor: "#0a6ed1" },
  text: { fontSize: 16, color: "#111111" },
  myText: { color: "#ffffff" },
  bar: { flexDirection: "row", alignItems: "center", gap: 8, padding: 8, borderTopWidth: 1, borderColor: "#e3e3e6" },
  field: { flex: 1, height: 38, fontSize: 16, paddingHorizontal: 14, borderRadius: 19, backgroundColor: "#f3f3f5" },
  send: { height: 38, justifyContent: "center", paddingHorizontal: 14, borderRadius: 19, backgroundColor: "#0a6ed1" },
  sendText: { fontSize: 15, fontWeight: "600", color: "#ffffff" },
});

AppRegistry.registerComponent("Reply", () => Reply);
