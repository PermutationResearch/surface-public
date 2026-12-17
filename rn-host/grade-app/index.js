// Shows an unchanged screen in a 390 x 844 box, the size Surface draws, on a
// magenta ground so the box can be found in the phone's picture. It is the
// feed, or the screen named in EXPO_PUBLIC_SCREEN when the app is started.
import React from "react";
import { AppRegistry, LogBox, Platform, StatusBar, View } from "react-native";
import "./feed/Feed.jsx";
import "./feed/Shapes.jsx";
import "./feed/Parts.jsx";
import "./feed/Account.jsx";
import "./feed/Inbox.jsx";
import "./feed/Booking.jsx";
import "./feed/Reply.jsx";
import "./feed/Signup.jsx";
import "./Keyboards.jsx";

LogBox.ignoreAllLogs(); // its banner would cover the screen

const SCREEN = process.env.EXPO_PUBLIC_SCREEN || "Feed";

// On Android the box starts 60 units down, clear of the top of the screen. An
// iPhone of 390 x 844 units has no room for that, so there it starts at the top.
const TOP = Platform.OS === "android" ? 60 : 0;

function Box({ children }) {
  return (
    <View style={{ flex: 1, backgroundColor: "#ff00ff" }}>
      <StatusBar hidden />
      <View style={{ marginTop: TOP, width: 390, height: 844, overflow: "hidden" }}>{children}</View>
    </View>
  );
}

AppRegistry.setWrapperComponentProvider(() => Box);
AppRegistry.registerRunnable("main", (params, mode) => AppRegistry.getRunnable(SCREEN)(params, mode));
