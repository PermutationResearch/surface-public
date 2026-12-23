# Next

The frame loop and the OptChat control plane are in place for the condo desk flows. These are the next cuts, one at a time.

1. Text shaping. Text uses the bundled Inter face, regular or semi-bold. Kerning, ligatures and right-to-left scripts are open.
2. More image sources. `Image` decodes PNG (not interlaced) and JPEG files from the `SURFACE_ASSETS` folder, in all five resize modes. Web addresses and other formats are open. A picture reaches the WASM painter as one fill per pixel, which is heavy for a screen of photos; an image stamp would fix that.
3. More of Compose. `Box` lays its children below each other instead of on top, theme colours and `when` are not read, and composables that take values become named stubs.
4. Collect device reference images for the diff endpoint and track mismatch counts alongside missing APIs.
5. Network record and replay on the session, stored in the recording beside storage and navigation.
6. Point the phone-farm agent at this API when the app source is this element tree. ADB remains the path when there is no source. Diff the simulator frame against the device screenshot.
7. Text selection, and a 2x framebuffer. Neither changes the agent log. The WASM painter already replays the current stamps.
8. Real iPhones, over a cable. This needs a Mac with Xcode's iOS platform, a developer signature, and an iPhone in Developer Mode to test on.
9. LDPlayer is tested with a stand-in for its `ldconsole.exe` only. Try it on Windows.
