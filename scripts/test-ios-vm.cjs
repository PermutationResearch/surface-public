// Exercises Surface over HTTP with an isolated 3.1.1 control-socket fixture.
// node scripts/test-ios-vm.cjs [path-to-surface] [--browser]
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } = require("node:fs");
const { createServer } = require("node:net");
const { join } = require("node:path");
const { createInterface } = require("node:readline");
const { setTimeout: delay } = require("node:timers/promises");
const { crc32, deflateSync } = require("node:zlib");

const width = 1179, height = 2556;
function chunk(name, bytes) {
  const out = Buffer.alloc(12 + bytes.length);
  out.writeUInt32BE(bytes.length);
  out.write(name, 4);
  bytes.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, -4)), out.length - 4);
  return out;
}
function frame() {
  const header = Buffer.from([0,0,0,0,0,0,0,0,8,6,0,0,0]);
  header.writeUInt32BE(width);
  header.writeUInt32BE(height, 4);
  const row = Buffer.alloc(1 + width * 4, 255);
  row[0] = 0;
  for (let x = 0; x < width; x++) row[x * 4 + 1] = x % 256;
  const data = deflateSync(Buffer.concat(Array(height).fill(row)));
  return Buffer.concat([Buffer.from("89504e470d0a1a0a","hex"), chunk("IHDR",header), chunk("IDAT",data), chunk("IEND",Buffer.alloc(0))]);
}
const png = frame();
const token = require("node:crypto").randomBytes(24).toString("hex");
const device = "/ios-vm-Fixture";
const events = [];
let lossless = true;

function answer(q, dir) {
  switch(q.t) {
    case "screenshot":
      if (q.save !== false) {
        assert.equal(q.format, "png");
        assert.ok(q.path.startsWith(dir + "/surface-iphone-"));
        writeFileSync(q.path, png);
      }
      return {ok:true, image:"preview", result:{lossless, screen:{width,height,scale:1/3,point_scale:3}}};
    case "key":
      events.push(q.name);
      return {ok:true};
    case "rpc":
      switch (q.method) {
        case "device.info": return {ok:true, result:{ios_version:"26.6.2",screen:{width:393,height:852,scale:3}}};
        case "apps.foreground": return {ok:true,result:{bundle_id:"com.apple.Preferences"}};
        case "ui.tree": return {ok:true,result:{elements:[
          {identifier:"general",label:"General",frame:{x:10,y:20,width:200,height:40},clickable:true,role:"button"},
          {identifier:"password",label:"Password",value:"never-share",role:"secureTextField",frame:{x:10,y:75,width:140,height:36}}
        ]}};
        case "input.tap": case "input.swipe": case "input.long_press":
        case "input.type": case "apps.launch": case "apps.open_url":
          events.push([q.method,q.params]);
          return {ok:true,result:{}};
      }
  }
  return {ok:false,error:"unknown fixture call"};
}

async function checkBrowser(url) {
  const browser = await require("playwright").chromium.launch({channel: process.env.CHROME_CHANNEL});
  try {
    const page = await browser.newPage({viewport:{width:1600,height:1500},deviceScaleFactor:2});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.on("request", r => { if (r.url().endsWith("/video")) errors.push(r.url()); });
    await page.goto(url);
    assert.equal(await page.locator("#connect").isVisible(),false,"iPhone dashboard prompted for a token");
    assert.equal(await page.evaluate(() => sessionStorage.getItem("surface-token")),null);
    assert.ok(!(await page.content()).includes(token),"Saved API token exposed in markup");
    await page.reload();
    assert.equal(await page.locator("#connect").isVisible(),false);
    await page.locator("#left .row").filter({hasText:"Fixture"}).first().click();
    await page.getByRole("button",{name:"1:1",exact:true}).click();
    await page.waitForFunction(w => document.querySelector(".phone.on canvas")?.width === w, width);
    const actual = await page.locator(".phone.on canvas").evaluate(c => {
      const box = c.getBoundingClientRect();
      const row = c.getContext("2d").getImageData(0,0,c.width,1).data;
      return [box.width*devicePixelRatio, box.height*devicePixelRatio, c.width,c.height,
        Array.from(row).every((v,i) => v === (i%4 ? 255 : (i/4)%256))];
    });
    assert.deepEqual(actual,[width,height,width,height,true]);
    const save = page.waitForEvent("download");
    await page.getByText("Save PNG",{exact:true}).click();
    assert.ok(readFileSync(await (await save).path()).equals(png));
    await page.click("#mode-control");
    assert.equal(await page.getByRole("button",{name:"Recent apps"}).count(),0);
    const typing = page.getByPlaceholder("Type on the device");
    await typing.pressSequentially("half a sent");
    // The list changes under it, as when another app comes to the front.
    await page.evaluate(() => { previousList = null; return refresh().then(renderPanel); });
    assert.equal(await typing.inputValue(),"half a sent","the draft is gone");
    await page.keyboard.type("ence");
    assert.equal(await typing.inputValue(),"half a sentence","the cursor left the field");
    await page.click("#fit");
    await page.waitForFunction(() => document.querySelector(".phone.on canvas").getBoundingClientRect().height < 1200);
    assert.deepEqual(errors,[]);
    console.log("Browser passed 1:1 pixels, PNG export, Fit and iOS controls");
  } finally { await browser.close(); }
}

async function checkProgress(url, input) {
  const browser = await require("playwright").chromium.launch({channel:process.env.CHROME_CHANNEL});
  try {
    const page = await browser.newPage();
    const send = data => input.write(JSON.stringify(data) + "\n");
    const sample = {stage:"extract",version:"26.6.2",written:250000000,total:1000000000,
      speed:500000,eta:1500,updated:Date.now()/1000};
    send(sample);
    await page.goto(url);
    await page.getByText("About 25 min left",{exact:true}).waitFor();
    assert.equal(await page.getByRole("progressbar").evaluate(bar => bar.position),0.25);
    await page.getByText("0.25 GB of 1.00 GB",{exact:true}).waitFor();
    send({...sample,updated:sample.updated-180});
    await page.getByText("Last estimate · 25 min left",{exact:true}).waitFor();
    send({...sample,written:500000000,eta:1000});
    await page.getByText("About 17 min left",{exact:true}).waitFor();
    assert.equal(await page.getByRole("progressbar").evaluate(bar => bar.position),0.5);
    send({stage:"restore"});
    await page.getByText("Restoring iOS",{exact:true}).waitFor();
    assert.equal(await page.getByRole("progressbar").count(),0);
    console.log("Extraction browser checks passed progress, ETA, pause, resume and restore");
  } finally { await browser.close(); }
}

async function run() {
  const live = process.argv.includes("--live");
  const socket = process.env.SURFACE_IOS_VM_SOCKET;
  if (live) assert.ok(socket, "Set SURFACE_IOS_VM_SOCKET to the running VM's socket");
  const dir = mkdtempSync("/tmp/surface-vm-");
  const folder = join(dir,"Fixture"), path = join(folder,"vphone.sock");
  mkdirSync(folder);
  const host = createServer(socket => {
    const lines = createInterface({input:socket});
    lines.once("line", line => socket.end(JSON.stringify(answer(JSON.parse(line),dir)) + "\n"));
  });
  if (!live) {
    host.listen(path);
    await once(host,"listening");
  }
  const server = spawn(process.argv[2] || "./target/release/surface",["serve","--bind","127.0.0.1:0","--adb","off","--local-dashboard"],{
    env:{...process.env, SURFACE_IOS_PROGRESS_STDIN:"1", SURFACE_IOS_VM_SOCKET:live ? socket : path, SURFACE_IOS_SIMULATORS:"", SURFACE_TOKEN:token,
      SURFACE_OPTCHAT_URL:"", SURFACE_OPTCHAT_DIR:dir, TMPDIR:dir}
  });
  try {
    const [line] = await once(createInterface({input:server.stderr}),"line", {
      signal: AbortSignal.timeout(30000)
    });
    const url = line.match(/http:\/\/127\.0\.0\.1:\d+/)?.[0];
    assert.ok(url,line);
    const request = (suffix,body) => fetch(url+"/v1/devices"+suffix,{
      method: body ? "POST" : "GET", headers:{Authorization:"Bearer "+token,"Content-Type":"application/json"},
      body:body && JSON.stringify(body)
    });
    async function waitForCount(n) {
      let state;
      for(let i=0;i<(live ? 300 : 60);i++) {
        state = await (await request("")).json();
        if(state.devices.length === n) return state.devices[0];
        await delay(100);
      }
      throw Error("Expected "+n+" VM devices. "+state.problem);
    }
    const phone = await waitForCount(1);
    if (live) {
      // Leave the real guest untouched. Keep its screen and UI text out of logs.
      assert.equal(phone.platform,"ios");
      assert.ok(phone.id.startsWith("ios-vm-") && phone.answering, "VM did not answer");
      const base = "/" + phone.id;
      const shot = await request(base+"/screenshot.png");
      assert.ok(shot.ok, "Could not get a lossless frame. Check portrait orientation.");
      const bytes = Buffer.from(await shot.arrayBuffer());
      assert.equal(bytes.subarray(0,8).toString("hex"),"89504e470d0a1a0a");
      assert.equal(bytes.readUInt32BE(16),phone.width);
      assert.equal(bytes.readUInt32BE(20),phone.height);
      const tree = await request(base+"/tree");
      assert.ok(tree.ok, "Guest accessibility request failed");
      const {layers} = await tree.json();
      assert.ok(Array.isArray(layers), "Missing accessibility layers");
      console.log(phone.id, "iOS", phone.ios, phone.width+"×"+phone.height, "lossless PNG,", layers.length, "layers");
      return;
    }
    assert.deepEqual([phone.platform, phone.ios, phone.width,phone.height,phone.density],["ios","26.6.2",width,height,3]);
    const shot = () => request(device+"/screenshot.png");
    assert.ok(Buffer.from(await (await shot()).arrayBuffer()).equals(png));
    lossless=false;
    assert.equal((await shot()).status,400,"JPEG fallback must not pass for native PNG");
    lossless=true;
    assert.equal((await fetch(url+"/v1/devices")).status,401);
    if(process.argv.includes("--browser")) await checkBrowser(url);
    const tree = await (await request(device+"/tree")).json();
    assert.equal(tree.layers[1].password,true);
    assert.ok(!JSON.stringify(tree).includes("never-share"));
    assert.deepEqual(tree.layers[0].frame,{x:30,y:60,w:600,h:120});
    const look = await (await request(device+"/look")).json();
    assert.match(look.screen,/General.*330,120/);
    async function act(body) {
      const result = await (await request(device+"/actions",body)).json();
      assert.ok(result.ok,result.detail);
    }
    await act({type:"tap",query:{testID:"general"}});
    await act({type:"swipe",from:[300,600],to:[900,120],ms:350});
    await act({type:"scroll",dy:300});
    await act({type:"long_press",x:30,y:90});
    await act({type:"type",text:"café",submit:true});
    await act({type:"open",app:"com.apple.Preferences"});
    await act({type:"home"});
    assert.deepEqual(events,[
      ["input.tap",{x:110,y:40}],["input.swipe",{from:[100,200],to:[300,40],seconds:0.35}],
      ["input.swipe",{from:[196.5,476],to:[196.5,376],seconds:0.35}],
      ["input.long_press",{x:10,y:30,seconds:0.7}],["input.type",{text:"café",delay_ms:0}],
      "return",["apps.launch",{bundle_id:"com.apple.Preferences"}],"home"
    ]);
    await new Promise(resolve=>host.close(resolve));
    await waitForCount(0);
    if(process.argv.includes("--browser")) await checkProgress(url,server.stdin);
    console.log("Socket fixture passed discovery, geometry, lossless PNG, layers, gestures, typing, app launch, Home and disconnect");
  } finally {
    if (server.pid && server.exitCode === null) {
      const stopped = once(server,"exit");
      server.kill();
      await stopped;
    }
    if (host.listening) await new Promise(resolve => host.close(resolve));
    rmSync(dir,{recursive:true,force:true});
  }
}
run().catch(error => {console.error(error);process.exitCode=1;});
