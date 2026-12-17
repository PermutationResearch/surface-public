# Next

The frame loop and the OptChat control plane are in place for the condo desk flows. These are the next cuts, one at a time.

1. A Kotlin Compose front end that lowers `Column`, `Text`, `Button`, and `LazyColumn` the way the SwiftUI subset does. Until then `.kt` stays a named stub. The JSX front end now accepts `StyleSheet.create`, fragments, style arrays, and a `Pressable` `pressed ? on : off` callback. The resting branch is painted. A press-down frame that swaps in the pressed branch is still open.
2. Text shaping. Text uses the bundled Inter face, regular or semi-bold. Kerning, ligatures, right-to-left scripts, `lineHeight` and a `Text` styled inside another `Text` are still open.
3. More image sources. `Image` decodes PNG and JPEG files from the `SURFACE_ASSETS` folder and scales them to cover. Web addresses, other formats and other resize modes are open. A picture reaches the WASM painter as one fill per pixel, which is heavy for a screen of photos; an image stamp would fix that.
4. Layout edges the flex subset skips: z-order, and the reversed directions. `row-reverse`, `column-reverse` and `wrap-reverse` lay out in normal order.
5. Collect device reference images for the diff endpoint and track mismatch counts alongside missing APIs.
6. Network record and replay on the session, stored in the recording beside storage and navigation.
7. Point the phone-farm agent at this API when the app source is this element tree. ADB remains the path when there is no source. Diff the simulator frame against the device screenshot.
8. Fling, text selection, and a 2x framebuffer. None of these change the agent log. The WASM painter already replays the current stamps. A press-down frame that swaps in the pressed style is still open.
