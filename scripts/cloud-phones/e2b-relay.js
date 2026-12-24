// Runs in the machine of a cloud phone, beside its Android. It passes each
// WebSocket on to one adb connection. Who may connect is E2B's to say: Surface
// starts these machines closed to everybody without their own token.
const { WebSocketServer, createWebSocketStream } = require("ws");
const net = require("net");

new WebSocketServer({ port: 9000, host: "0.0.0.0" }).on("connection", (socket) => {
  const outside = createWebSocketStream(socket);
  const android = net.connect(5555, "127.0.0.1");
  android.setNoDelay(true);
  outside.pipe(android).pipe(outside);
  outside.on("error", () => android.destroy());
  android.on("error", () => outside.destroy());
});
