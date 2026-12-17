import { AppRegistry, Image, View } from "react-native";

const dot = require("./parts/dot.png");

function PictureSizes() {
  return (
    <View>
      <Image source={dot} />
      <Image source={dot} style={{ width: "100%", aspectRatio: 1 }} />
      <Image source={dot} style={{ width: 24, height: 24 }} />
      <Image source={{ uri: "https://example.org/a.jpg" }} />
    </View>
  );
}

AppRegistry.registerComponent("PictureSizes", () => PictureSizes);
