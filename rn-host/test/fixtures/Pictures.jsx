import { AppRegistry, Image, View } from "react-native";
import imported from "./parts/dot.png";

const required = require("./parts/dot.png");

function Pictures() {
  return (
    <View>
      <Image source={imported} />
      <Image source={required} />
      <Image source={{ uri: "https://example.org/a.jpg" }} />
    </View>
  );
}

AppRegistry.registerComponent("Pictures", () => Pictures);
