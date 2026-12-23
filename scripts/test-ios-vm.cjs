// Exercises Surface over HTTP with an isolated 3.1.1 control-socket fixture.
// node scripts/test-ios-vm.cjs [path-to-surface] [--browser]
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { existsSync, mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } = require("node:fs");
const { createServer } = require("node:net");
const { join } = require("node:path");
const { createInterface } = require("node:readline");
const { setTimeout: delay } = require("node:timers/promises");
const { crc32, deflateSync } = require("node:zlib");

// An IPA with little more than what says which app it is.
function ipa(id, needs) {
  const name = Buffer.from("Payload/A.app/Info.plist");
  const body = Buffer.from(`<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>${id}</string><key>MinimumOSVersion</key><string>${needs}</string></dict></plist>`);
  const head = Buffer.alloc(30), list = Buffer.alloc(46), end = Buffer.alloc(22);
  head.writeUInt32LE(0x04034b50); list.writeUInt32LE(0x02014b50); end.writeUInt32LE(0x06054b50);
  for (const [part, at] of [[head, 14], [list, 16]]) {
    part.writeUInt32LE(crc32(body), at);
    part.writeUInt32LE(body.length, at + 4);
    part.writeUInt32LE(body.length, at + 8);
    part.writeUInt16LE(name.length, at + 12);
  }
  end.writeUInt16LE(1, 8); end.writeUInt16LE(1, 10);
  end.writeUInt32LE(list.length + name.length, 12);
  end.writeUInt32LE(head.length + name.length + body.length, 16);
  return Buffer.concat([head, name, body, list, name, end]);
}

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
let lossless = true, broken = false, lock = {};
const report = "/var/mobile/Library/Logs/CrashReporter/My App-2026-12-22-101500.ips";

function answer(q, dir) {
  switch(q.t) {
    case "screenshot":
      if (q.save !== false) {
        assert.equal(q.format, "png");
        assert.ok(q.path.startsWith(dir + "/surface-iphone-"));
        writeFileSync(q.path, png);
      }
      return {ok:true, image:"preview", result:{lossless, screen:{width,height,scale:1/3,point_scale:3}}};
    case "push":
      assert.ok(readFileSync(q.local).includes("CFBundleIdentifier"), "the phone gets the app itself");
      events.push(["push", q.path]);
      return {ok:true, result:{path:q.path}};
    case "key":
      events.push(q.name);
      return {ok:true};
    case "rpc":
      switch (q.method) {
        case "device.info": return {ok:true, result:{ios_version:"26.6.2",screen:{width:393,height:852,scale:3},lock}};
        case "screen.unlock":
          events.push(q.method);
          lock = {};
          return {ok:true,result:{}};
        case "apps.foreground": return {ok:true,result:{bundle_id:"com.apple.Preferences"}};
        case "ui.tree": return {ok:true,result:{elements:[
          {identifier:"general",label:"General",frame:{x:10,y:20,width:200,height:40},clickable:true,role:"button"},
          {identifier:"password",label:"Password",value:"never-share",role:"secureTextField",frame:{x:10,y:75,width:140,height:36}}
        ]}};
        case "apps.install":
          events.push([q.method,q.params]);
          return broken ? {ok:false,error:"no space left"} : {ok:true,result:{}};
        case "logs.crashes": return {ok:true,result:{count:1,crashes:[{path:report,name:report.split("/").pop(),process:"My App",size:9,mtime:5}]}};
        case "logs.crash":
          assert.equal(q.params.path,report);
          return {ok:true,result:{content:"it crashed",truncated:false}};
        case "logs.syslog":
          events.push([q.method,q.params]);
          return {ok:true,result:{entries:[{message:"hello"}],truncated:false}};
        case "files.remove":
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

async function checkApps(url, request) {
  const send = async (path, body, type = "application/json") => {
    const reply = await fetch(url + "/v1/android-apps" + path, {method:"POST",
      headers:{Authorization:"Bearer "+token,"Content-Type":type}, body});
    return reply.json();
  };
  const install = async id => (await send(`/${id}/install`, JSON.stringify({devices:["ios-vm-Fixture"],by:"You"}))).phones[0];
  const upload = data => send("", data, "application/octet-stream");
  events.length = 0;
  await upload(ipa("org.example.my-app","17.0"));
  const done = await install("org.example.my-app");
  assert.ok(done.ok, done.detail);
  const there = "/private/var/tmp/surface-org.example.my-app.ipa";
  const put = [["push",there],["apps.install",{path:there}]];
  assert.deepEqual(events,[...put,["apps.launch",{bundle_id:"org.example.my-app"}]]);

  events.length = 0;
  broken = true;
  assert.match((await install("org.example.my-app")).detail,/no space left/);
  assert.deepEqual(events,[...put,["files.remove",{path:there}]],"a failed install leaves nothing behind");
  events.length = 0;
  await upload(ipa("org.example.newer","27.0"));
  assert.match((await install("org.example.newer")).detail,/needs iOS 27.0.*has 26.6.2/);
  assert.deepEqual(events,[],"nothing is sent that cannot run");

  const crashes = (await (await request(device+"/crashes")).json()).crashes;
  assert.deepEqual(crashes,[{name:"My App-2026-12-22-101500.ips",process:"My App",bytes:9,at:5}]);
  assert.equal((await (await request(device+"/crashes",{name:crashes[0].name})).json()).text,"it crashed");
  assert.equal((await request(device+"/crashes",{name:"../../../etc/passwd"})).status,400);
  const log = await (await request(device+"/system-log",{seconds:0.5,process:"My App"})).json();
  assert.deepEqual(log.lines,[{message:"hello"}]);
  assert.deepEqual(events,[["logs.syslog",{seconds:0.5,max_lines:500,process:"My App"}]]);
  assert.equal((await request(device+"/system-log",{seconds:600})).status,400);
  console.log("Apps passed install, a failed install, the iOS version, crash reports and logs");
}

async function checkInstallPage(url, ipaFile) {
  const browser = await require("playwright").chromium.launch({channel:process.env.CHROME_CHANNEL});
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(url);
    await page.click("#install-open");
    await page.setInputFiles("#install-file",{name:"My.ipa",mimeType:"application/octet-stream",buffer:ipaFile});
    await page.click("#install-start");
    await page.getByText("Done: installed and opened org.example.page").waitFor();
    const kept = await page.locator("#install-app option:checked").textContent();
    assert.equal(kept,"org.example.page, iPhone");
    assert.deepEqual(errors,[]);
    console.log("The page installed an IPA on the iPhone");
  } finally { await browser.close(); }
}

// The same phone, as an agent program gets it from `surface mcp`.
async function checkMcp(binary, url, dir, request) {
  const mcp = spawn(binary, ["mcp","--url",url,"--agent","mcp-test"], {
    env:{...process.env, SURFACE_TOKEN:token}, stdio:["pipe","pipe","inherit"]
  });
  const lines = createInterface({input:mcp.stdout})[Symbol.asyncIterator]();
  let id = 0;
  async function ask(method, params) {
    mcp.stdin.write(JSON.stringify({jsonrpc:"2.0",id:++id,method,params}) + "\n");
    const reply = JSON.parse((await lines.next()).value);
    assert.equal(reply.id,id);
    assert.ok(reply.result,JSON.stringify(reply));
    return reply.result;
  }
  async function call(name, given={}, failed=false) {
    const out = await ask("tools/call",{name,arguments:given});
    assert.equal(out.isError,failed,JSON.stringify(out));
    return out.content[0].text ?? out.content[0];
  }
  const holder = async () => (await (await request(device)).json()).claimed_by;
  const phone = device.slice(1);
  await ask("initialize",{protocolVersion:"2025-11-25",capabilities:{},clientInfo:{name:"test",version:"1"}});
  mcp.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
  assert.ok((await ask("tools/list")).tools.some(tool => tool.name === "act"));

  assert.match(await call("phones"),new RegExp(phone + ": .*iOS 26.6.2, on"));
  assert.match(await call("claim"),new RegExp("^Yours: " + phone));
  assert.equal(await holder(),"mcp-test");
  assert.match(await call("look",{phone}),/^Look \d+, .*\n[^]*General/);
  // It is locked after each start. Only a person has its passcode.
  const open = {phone,actions:[{type:"open",app:"org.example.app"}]};
  events.length = 0;
  lock = {locked:true,passcode_enabled:true};
  assert.match(await call("act",open,true),/for a person to enter/);
  assert.deepEqual(events,[]);
  lock = {locked:true,passcode_enabled:false};
  await call("act",open);
  assert.deepEqual(events,["screen.unlock",["apps.launch",{bundle_id:"org.example.app"}]]);
  lock = {screen_off:true};
  await call("claim",{phone});
  assert.equal(events.at(-1),"screen.unlock");
  const before = events.length;
  const done = await call("act",{phone,actions:[
    {type:"wait",query:{testID:"general"}}, {type:"tap",query:{testID:"general"}}
  ]});
  assert.match(done,/^2 of 2 done: tapped\n\nLook/);
  assert.deepEqual(events.slice(before),[["input.tap",{x:110,y:40}]]);
  assert.match(await call("act",{phone,actions:[{type:"assert",query:{label:"Nowhere"}},{type:"home"}]},true),/^0 of 2 done: nothing/);
  const shot = await call("screenshot",{phone});
  assert.equal(shot.mimeType,"image/png");
  assert.ok(Buffer.from(shot.data,"base64").equals(png));

  const app = "org.example.mcp";
  const saved = await fetch(url+"/v1/android-apps",{method:"POST",body:ipa(app,"17.0"),
    headers:{Authorization:"Bearer "+token,"Content-Type":"application/octet-stream"}});
  assert.ok(saved.ok,await saved.text());
  assert.ok((await call("apps")).includes(app));
  assert.match(await call("install",{phone,app}),/installed and opened org.example.mcp/);
  await call("install",{phone,app:"org.example.none"},true);
  assert.ok(Array.isArray(JSON.parse(await call("crashes",{phone})).crashes));
  assert.ok(JSON.parse(await call("system_log",{phone,seconds:0.1})).lines);

  // It goes, and its phone is free again.
  mcp.stdin.end();
  await once(mcp,"exit");
  assert.equal(mcp.exitCode,0);
  assert.equal(await holder(),null);

  // Without the server's key it says so, and leaves none behind.
  const env = {...process.env, SURFACE_OPTCHAT_DIR:join(dir,"elsewhere")};
  delete env.SURFACE_TOKEN;
  const lost = spawn(binary,["mcp","--url",url],{env,stdio:["ignore","ignore","pipe"]});
  const [why] = await once(createInterface({input:lost.stderr}),"line");
  assert.match(why,/there is no key in .*elsewhere/);
  assert.ok(!existsSync(join(dir,"elsewhere")));
  console.log("MCP passed claims, looks, actions, pictures, installs, reports and leaving");
}

async function run() {
  const dir = mkdtempSync("/tmp/surface-vm-");
  const folder = join(dir,"Fixture"), path = join(folder,"vphone.sock");
  mkdirSync(folder);
  const host = createServer(socket => {
    const lines = createInterface({input:socket});
    lines.once("line", line => socket.end(JSON.stringify(answer(JSON.parse(line),dir)) + "\n"));
  });
  host.listen(path);
  await once(host,"listening");
  const server = spawn(process.argv[2] || "./target/release/surface",["serve","--bind","127.0.0.1:0","--adb","off","--local-dashboard"],{
    env:{...process.env, SURFACE_IOS_PROGRESS_STDIN:"1", SURFACE_IOS_VM_SOCKET:path, SURFACE_IOS_SIMULATORS:"", SURFACE_TOKEN:token,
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
      for(let i=0;i<60;i++) {
        state = await (await request("")).json();
        if(state.devices.length === n) return state.devices[0];
        await delay(100);
      }
      throw Error("Expected "+n+" VM devices. "+state.problem);
    }
    const phone = await waitForCount(1);
    assert.deepEqual([phone.platform, phone.ios, phone.width,phone.height,phone.density],["ios","26.6.2",width,height,3]);
    const shot = () => request(device+"/screenshot.png");
    assert.ok(Buffer.from(await (await shot()).arrayBuffer()).equals(png));
    lossless=false;
    assert.equal((await shot()).status,400,"JPEG fallback must not pass for native PNG");
    lossless=true;
    assert.equal((await fetch(url+"/v1/devices")).status,401);
    // Only the Rust server installs apps on phones. It has a page of its own,
    // while these browser checks are for the standalone app's.
    const apps = await fetch(url+"/v1/android-apps",{headers:{Authorization:"Bearer "+token}});
    const browser = process.argv.includes("--browser");
    if(browser && !apps.ok) await checkBrowser(url);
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
    if(apps.ok) {
      await checkApps(url,request);
      broken = false;
      await checkMcp(process.argv[2] || "./target/release/surface",url,dir,request);
      if(browser) await checkInstallPage(url,ipa("org.example.page","17.0"));
    }
    await new Promise(resolve=>host.close(resolve));
    await waitForCount(0);
    if(browser && !apps.ok) await checkProgress(url,server.stdin);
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
