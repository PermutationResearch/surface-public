// src/start-fleet.mjs
import { runFleet } from "./worker.mjs";

const fleet = [
  { id: "127.0.0.1:5555", accountIds: ["acc1"] },
  // add more devices here
];

async function loop() {
  while (true) {
    const results = await runFleet(fleet, { concurrency: 3, timeoutMs: 20_000 });
    console.log(JSON.stringify(results, null, 2));
    await new Promise((r) => setTimeout(r, 30_000));
  }
}

loop().catch(console.error);
