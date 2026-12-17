// What ordinary screens use and the feed and the shapes do not, one thing to a
// band. Every band is set 48 units apart from the top, so a difference in one
// cannot move the next. `grade --parts` reports each band by name.
import { AppRegistry, Button, Image, StyleSheet, Switch, Text, TextInput, View } from "react-native";

const wide = require("./photos/lake.jpg");
const words = "The quick brown fox jumps over the lazy dog and then keeps on running down the road";

const bands = {
  "letter spacing": <Text style={{ fontSize: 24, fontWeight: "700", letterSpacing: 0.7 }}>Settings</Text>,
  "line height": <Text style={{ fontSize: 13, lineHeight: 22 }}>{words}</Text>,
  "text in text": (
    <Text style={{ fontSize: 15 }}>
      Read by <Text style={{ fontWeight: "700", color: "#0a84ff" }}>Ana Ruiz</Text> and 12 others
    </Text>
  ),
  "one line, cut": <Text numberOfLines={1} style={{ fontSize: 15 }}>{words}</Text>,
  "right, italic, underline": (
    <View>
      <Text style={{ fontSize: 14, textAlign: "right" }}>On the right</Text>
      <Text style={{ fontSize: 14, fontStyle: "italic", textDecorationLine: "underline" }}>Slanted and underlined</Text>
    </View>
  ),
  opacity: (
    <View style={{ opacity: 0.4, flexDirection: "row" }}>
      <View style={{ width: 60, height: 36, backgroundColor: "#e0457b" }} />
      <Text style={{ fontSize: 15 }}>Faded with its box</Text>
    </View>
  ),
  "hairlines on one side": (
    <View style={{ borderTopWidth: StyleSheet.hairlineWidth, borderBottomWidth: 1, borderColor: "#3c3c43", height: 30 }} />
  ),
  "corners one by one": (
    <View
      style={{ width: 120, height: 36, backgroundColor: "#2f6fed", borderTopLeftRadius: 16, borderBottomRightRadius: 8 }}
    />
  ),
  "least and most": (
    <View style={{ flexDirection: "row" }}>
      <View style={{ width: 200, maxWidth: 90, minHeight: 30, backgroundColor: "#1f9d55" }} />
      <View style={{ width: "40%", paddingLeft: "5%", height: 30, backgroundColor: "#f2a900" }}>
        <View style={{ flex: 1, backgroundColor: "#111111" }} />
      </View>
    </View>
  ),
  shadow: (
    <View
      style={{
        width: 160, height: 28, borderRadius: 8, backgroundColor: "#ffffff",
        shadowColor: "#000000", shadowOpacity: 0.25, shadowRadius: 4, shadowOffset: { width: 0, height: 2 },
      }}
    />
  ),
  switch: (
    <View style={{ flexDirection: "row", gap: 20 }}>
      <Switch value={true} />
      <Switch value={false} />
    </View>
  ),
  "text field": (
    <View style={{ flexDirection: "row", gap: 10 }}>
      <TextInput value="Typed" style={{ fontSize: 15, width: 120, height: 34, borderWidth: 1, borderColor: "#c6c6c8", paddingHorizontal: 8 }} />
      <TextInput placeholder="Search" style={{ fontSize: 15, width: 120, height: 34, paddingHorizontal: 8 }} />
    </View>
  ),
  button: <View style={{ width: 120 }}><Button title="Save" onPress={() => {}} /></View>,
  "moved and turned": (
    <View style={{ flexDirection: "row", gap: 30 }}>
      <View style={{ width: 40, height: 30, backgroundColor: "#7a3ff2", transform: [{ translateX: 10 }, { scale: 0.8 }] }} />
      <View style={{ width: 30, height: 30, backgroundColor: "#111111", transform: [{ rotate: "45deg" }] }} />
    </View>
  ),
  "in front": (
    <View>
      <View style={{ width: 80, height: 30, backgroundColor: "#e0457b", zIndex: 2 }} />
      <View style={{ width: 80, height: 30, backgroundColor: "#2f6fed", position: "absolute", left: 40, top: 5 }} />
    </View>
  ),
  "picture, contained": <Image source={wide} resizeMode="contain" style={{ width: 120, height: 36, backgroundColor: "#eeeeee" }} />,
};

function Parts() {
  return (
    <View style={{ flex: 1, backgroundColor: "#ffffff" }}>
      {Object.entries(bands).map(([name, part], i) => (
        <View key={name} testID={name} style={{ position: "absolute", left: 16, top: 60 + i * 48, width: 358 }}>
          {part}
        </View>
      ))}
    </View>
  );
}

AppRegistry.registerComponent("Parts", () => Parts);
