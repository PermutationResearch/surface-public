import React, { useState } from "react";
import { Text } from "react-native";
import { greet } from "./greet.js";

export function Greeting({ name }) {
  const [text] = useState(() => greet(name));
  return <Text>{text}</Text>;
}
