import React from "react";
import { AppRegistry, View } from "react-native";
import { Greeting } from "./parts/Greeting";
import Footer from "./parts";

AppRegistry.registerComponent("MultiFile", () => () => (
  <View>
    <Greeting name="Ada" />
    <Footer />
  </View>
));
