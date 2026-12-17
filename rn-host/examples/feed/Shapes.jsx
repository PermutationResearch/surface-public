// Boxes, borders and pictures the feed does not have: sizes and places off the
// pixel grid, borders over backgrounds, round pictures of many sizes, and
// things that stick out of their row. It checks drawing rules that were
// worked out on the feed against a screen they were not worked out on.
import { AppRegistry, Image, StyleSheet, Text, View } from "react-native";

const photos = {
  lake: require("./photos/lake.jpg"),
  dunes: require("./photos/dunes.jpg"),
  cliffs: require("./photos/cliffs.jpg"),
  coffee: require("./photos/coffee.jpg"),
  flower: require("./photos/flower.jpg"),
  street: require("./photos/street.jpg"),
  field: require("./photos/field.jpg"),
};
const icons = { heart: require("./icons/heart.png"), send: require("./icons/send.png"), home: require("./icons/home.png") };

function Shapes() {
  return (
    <View style={styles.screen}>
      <Text style={styles.title}>Boxes</Text>
      <View style={styles.row}>
        <View style={[styles.box, { borderRadius: 4, backgroundColor: "#2f6fed" }]} />
        <View style={[styles.box, { borderRadius: 8, backgroundColor: "#e0457b", width: 50.5 }]} />
        <View style={[styles.box, { borderRadius: 12.5, backgroundColor: "#1f9d55", height: 37.3 }]} />
        <View style={[styles.box, { borderRadius: 22, backgroundColor: "#111111" }]} />
        <View style={[styles.box, { borderRadius: 3, backgroundColor: "#f2a900", width: 71, height: 29 }]} />
        <View style={[styles.box, { backgroundColor: "#7a3ff2", width: 33.3, height: 33.3 }]} />
      </View>
      <View style={styles.rule} />
      <Text style={styles.title}>Borders</Text>
      <View style={styles.row}>
        <View style={[styles.box, { borderWidth: 1, borderColor: "#111111" }]} />
        <View style={[styles.box, { borderWidth: 2, borderColor: "#2f6fed", borderRadius: 10 }]} />
        <View style={[styles.box, { borderWidth: 3, borderColor: "#e0457b", borderRadius: 22 }]} />
        <View style={[styles.box, { borderWidth: 1.5, borderColor: "#1f9d55", borderRadius: 6, backgroundColor: "#e8f7ee" }]} />
        <View style={[styles.box, { borderWidth: 4, borderColor: "#f2a900", borderRadius: 16, backgroundColor: "#111111", width: 60 }]} />
        <View style={[styles.box, { borderWidth: 1, borderColor: "#737373", borderRadius: 22, width: 90, height: 31 }]} />
      </View>
      <View style={styles.thin} />
      <Text style={styles.title}>Pictures</Text>
      <View style={styles.row}>
        <Image source={photos.coffee} style={{ width: 24, height: 24, borderRadius: 12 }} />
        <Image source={photos.flower} style={{ width: 40, height: 40, borderRadius: 20 }} />
        <Image source={photos.street} style={{ width: 64, height: 64, borderRadius: 32 }} />
        <Image source={photos.field} style={{ width: 47, height: 47, borderRadius: 23.5 }} />
        <Image source={photos.dunes} style={{ width: 100, height: 100, borderRadius: 50 }} />
        <Image source={icons.heart} style={{ width: 24, height: 24 }} />
        <Image source={icons.send} style={{ width: 32, height: 32 }} />
      </View>
      <View style={styles.row}>
        <Image source={photos.cliffs} style={{ width: 120, height: 60 }} />
        <Image source={photos.lake} style={{ width: 80, height: 110, borderRadius: 8 }} />
        <Image source={photos.dunes} style={{ width: 70, height: 70, borderRadius: 20 }} />
        <Image source={photos.coffee} style={{ width: 55.5, height: 41, borderRadius: 4 }} />
        <Image source={icons.home} style={{ width: 20, height: 20 }} />
      </View>
      <View style={styles.thirds}>
        <View style={[styles.third, { backgroundColor: "#2f6fed" }]} />
        <View style={[styles.third, { backgroundColor: "#e0457b", borderRadius: 9 }]} />
        <Image source={photos.lake} style={[styles.third, { borderRadius: 14 }]} />
        <View style={[styles.third, { borderWidth: 2, borderColor: "#111111", borderRadius: 30 }]} />
      </View>
      <View style={styles.ring}>
        <Image source={photos.flower} style={{ width: 86, height: 86, borderRadius: 43 }} />
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#ffffff" },
  title: { fontSize: 15, fontWeight: "600", color: "#111111", marginLeft: 12.4, marginTop: 9.7 },
  row: { flexDirection: "row", alignItems: "center", gap: 9.5, marginHorizontal: 12.4, marginVertical: 7.2 },
  box: { width: 44, height: 44 },
  rule: { height: 1, backgroundColor: "#e6e6e6" },
  thin: { height: 0.5, backgroundColor: "#111111", marginHorizontal: 20 },
  thirds: { flexDirection: "row", gap: 7, marginHorizontal: 11, marginVertical: 8, height: 61 },
  third: { flex: 1 },
  ring: {
    width: 100,
    height: 100,
    borderRadius: 50,
    borderWidth: 3,
    borderColor: "#e0457b",
    alignItems: "center",
    justifyContent: "center",
    marginLeft: 145.6,
    marginTop: 6.1,
  },
});

AppRegistry.registerComponent("Shapes", () => Shapes);
