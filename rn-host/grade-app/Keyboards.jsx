// Gives a field of every kind the focus in turn and logs the keyboard iOS puts
// up for it, as the app itself is told. Read the log of `expo start`.
//   EXPO_PUBLIC_SCREEN=Keyboards npx expo start ...
import { useEffect, useRef, useState } from "react";
import { AppRegistry, Keyboard, TextInput, View } from "react-native";

// The password comes last: the field after one gets no row of suggestions, which
// is 27 units, whatever its kind.
const KINDS = [
  ...["default", "email-address", "url", "web-search", "twitter", "ascii-capable", "visible-password",
    "numbers-and-punctuation", "numeric", "number-pad", "decimal-pad", "phone-pad"].map((keyboardType) => ({ keyboardType })),
  { multiline: true },
  { autoCorrect: false },
  { spellCheck: false },
  { autoCorrect: false, spellCheck: false },
  { secureTextEntry: true },
];

function Keyboards() {
  const [at, setAt] = useState(0);
  const field = useRef(null);
  useEffect(() => {
    const said = Keyboard.addListener("keyboardDidShow", ({ endCoordinates: end }) =>
      console.log(`keyboard ${JSON.stringify(KINDS[at])} ${end.screenY} ${end.height}`));
    const show = setTimeout(() => field.current?.focus(), 300);
    const hide = setTimeout(() => Keyboard.dismiss(), 1500);
    const next = setTimeout(() => (at + 1 < KINDS.length ? setAt(at + 1) : console.log("keyboards done")), 2300);
    return () => {
      said.remove();
      [show, hide, next].forEach(clearTimeout);
    };
  }, [at]);
  return (
    <View style={{ flex: 1, paddingTop: 100, backgroundColor: "#ffffff" }}>
      <TextInput key={at} ref={field} style={{ height: 40, backgroundColor: "#eeeeee" }} {...KINDS[at]} />
    </View>
  );
}

AppRegistry.registerComponent("Keyboards", () => Keyboards);
