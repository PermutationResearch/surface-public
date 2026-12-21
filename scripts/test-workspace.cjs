// Run with Playwright available. Only touches a disposable loopback server.
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const {spawn}=require('node:child_process');
const {once}=require('node:events');
const {tmpdir}=require('node:os');
async function run() {
  const dir=fs.mkdtempSync(path.join(tmpdir(),'surface-board-'));
  const base=path.resolve(__dirname,'..');
  const child=spawn(path.join(base,'surface'),['serve','--local-dashboard','--bind','127.0.0.1:0','--adb','off','--no-ios'],
    {cwd:dir,env:{...process.env,SURFACE_OPTCHAT_DIR:dir,SURFACE_TOKEN:'workspace-test'}});
  let browser;
  try {
    const [msg]=await once(child.stderr,'data');
    const url=new URL(msg.toString().trim().split(' ').pop());
    const post=async (route,data)=>{
      const res=await fetch(new URL('/v1/'+route,url),{method:'POST',headers:{Authorization:'Bearer workspace-test','Content-Type':'application/json'},body:JSON.stringify(data)});
      assert.equal(res.status,200);
      return res.json();
    };
    browser=await chromium.launch({channel:process.env.CHROME_CHANNEL});
    const page=await browser.newPage({viewport:{width:1440,height:900}});
    page.setDefaultTimeout(6000);
    const errors=[];
    page.on('pageerror',err=>{console.error(err.message);errors.push(err.message);});
    await page.goto(url.href);
    await page.waitForSelector('#empty:visible');
    for (const device of ['phone','tablet','small']) {
      const {session}=await post('chats',{agent:'Local runner',name:'Test '+device,device});
      const {report}=await post('chats/'+session.id+'/subagents',{task:'ticket'});
      assert.equal(report.done,17);
    }
    await page.waitForSelector('.frame.live');
    assert.equal(await page.locator('.frame.live').count(),3);
    await page.waitForFunction(()=>document.querySelectorAll('.frame:not(.live)').length>15&&
      [...document.querySelectorAll('.frame span')].every(s=>!s.textContent.includes('Loading')));
    await page.setViewportSize({width:672,height:895});
    for(const selector of ['aside','#board','#inspector']) assert.ok(await page.locator(selector).isVisible());
    if (process.env.BOARD_SHOT) await page.screenshot({path:process.env.BOARD_SHOT});
    await page.locator('.frame').first().click();
    await page.locator('#detail').getByText('Tickets',{exact:true}).first().waitFor();
    await page.locator('.layer').first().click();
    await page.getByText(/X 0/).waitFor();
    await page.click('[data-tab=notes]');
    await page.fill('#detail textarea','Review this flow');
    await page.click('text=Post comment');
    await page.click('text=Resolve');
    await page.waitForSelector('text=Reopen');
    await page.click('#plus');
    await page.click('#all');
    await page.click('[data-view=recordings]');
    assert.equal(await page.locator('.frame.live').count(),0);
    await page.click('#overview');
    await page.fill('#search','tablet');
    assert.equal(await page.locator('.frame.live').count(),1);
    await page.locator('.frame.live').click();
    await page.click('text=Open live screen');
    await page.waitForFunction(()=>document.querySelector('.phone canvas').width===768);
    await page.click('#return');
    await page.click('#overview');
    await page.click('[data-view=simulators]');
    assert.equal(await page.locator('.frame').count(),3);
    await page.click('[data-view=builds]');
    await page.click('#examples button');
    await page.waitForSelector('.phone.on');
    await page.setViewportSize({width:390,height:844});
    await page.click('#return');
    await page.click('#sidebar');
    await page.click('#new');
    await page.check('#make-example');
    await page.click('#make .main');
    await page.waitForFunction(()=>document.querySelectorAll('.frame.live').length===5);
    if (process.env.PREVIEW_INPUTS) {
      await page.setViewportSize({width:1440,height:900});
      for(const [suffix,os] of [['apk','Android'],['ipa','iOS']]){
        await page.click('[data-view=builds]');
        await page.setInputFiles('#binary',path.join(process.env.PREVIEW_INPUTS,'Welcome.'+suffix));
        await page.waitForSelector('.phone.on');
        await page.click('#mode-control');
        await page.locator('#detail').getByText('Hello from '+os,{exact:true}).waitFor();
      }
      console.log('Both development builds imported through the browser');
    }
    await page.setViewportSize({width:1440,height:900});
    await page.click('[data-view=builds]');
    await page.click('#compare');
    await page.waitForFunction(n=>document.querySelectorAll('.frame.live').length===n,process.env.PREVIEW_INPUTS?10:8);
    if (process.env.PACKAGE_INPUTS) {
      page.setDefaultTimeout(15000);
      for (const [file, first, next, x, y] of [
        ['Mori.apk','Open settings','General',311,679],
        ['musike.ipa','Search music','Genres',112,343]
      ]) {
        await page.click('[data-view=builds]');
        await page.setInputFiles('#binary',path.join(process.env.PACKAGE_INPUTS,file));
        const detail=page.locator('#detail');
        await detail.getByText(first,{exact:true}).first().waitFor();
        const live=page.locator('.phone.on canvas');
        await page.waitForFunction(()=>document.querySelector('.phone.on canvas')?.width===390);
        const box=await live.boundingBox();
        await page.mouse.click(box.x+x*box.width/390,box.y+y*box.height/844);
        await detail.getByText(next,{exact:true}).first().waitFor();
        if(file.endsWith('.ipa')) {
          await page.mouse.click(box.x+120*box.width/390,box.y+84*box.height/844);
          await page.keyboard.type('surface');
          await detail.getByText('surface',{exact:true}).first().waitFor();
        }
        const downloaded=page.waitForEvent('download');
        await page.click('#save');
        const png=fs.readFileSync(await (await downloaded).path());
        assert.deepEqual([png.readUInt32BE(16),png.readUInt32BE(20)],[390,844]);
        await page.click('#return');
        await page.locator('.frame:not(.live)').last().click();
        await page.waitForSelector('#detail canvas');
        await page.click('text=Open live screen');
        await page.click('text=Close session');
        await page.waitForSelector('#viewer',{state:'hidden'});
        console.log('Browser verified '+file+' input, PNG export, frame review and close');
      }
    }
    if (process.env.NATIVE_INPUTS) {
      for (const [file, engine] of [['Split.apk','Android · DEX'],['Split.ipa','iOS · ARM64 · UIKit']]) {
        await page.click('[data-view=builds]');
        await page.check('#native-only');
        await page.setInputFiles('#binary',path.join(process.env.NATIVE_INPUTS,file));
        await page.waitForSelector('.phone.on');
        await page.click('#mode-control');
        const detail=page.locator('#detail');
        await detail.getByText(engine,{exact:true}).first().waitFor();
        const box=await page.locator('.phone.on canvas').boundingBox();
        const tap=y=>page.mouse.click(box.x+box.width/2,box.y+y*box.height/844);
        await tap(152);
        await page.keyboard.type('125');
        await tap(253);
        await page.keyboard.type('4');
        await tap(374);
        await detail.getByText('$36.88 per person',{exact:true}).waitFor();
        await tap(570);
        await detail.getByText('Choose a tip to split the check',{exact:true}).waitFor();
        await page.click('text=Close session');
        await page.waitForSelector('#viewer',{state:'hidden'});
        console.log('Browser verified native input, calculation and reset for '+file);
      }
    }
    if (process.env.TEST_RELEASES) {
      page.setDefaultTimeout(25000);
      const live=page.locator('.phone.on canvas');
      const detail=page.locator('#detail');
      const launch=async name=>{
        await page.click('[data-view=builds]');
        await page.locator('#releases button').filter({hasText:name}).click();
        await live.waitFor();
        await page.click('#mode-control');
        await page.waitForFunction(()=>document.querySelector('.phone.on canvas')?.width===390);
      };
      const pixel=async color=>{
        await page.waitForFunction(expected=>{
          const c=document.querySelector('.phone.on canvas');
          return c && Array.from(c.getContext('2d').getImageData(195,240,1,1).data).join(',')===expected;
        },color);
      };
      await launch('Expression Evaluator');
      await live.focus();
      for (const [expr,ans] of [['x=12','12.0'],['x+8','20.0'],['sqrt(81)','9.0']]) {
        await page.keyboard.type(expr);
        await page.keyboard.press('Enter');
        await detail.getByText(ans,{exact:true}).waitFor();
      }
      console.log('Verified repeated calculations through the APK editor');
      await launch('Bad Pixel Detector');
      await detail.getByText('Swipe on screen to change color',{exact:true}).waitFor();
      const box=await live.boundingBox();
      await page.mouse.move(box.x+box.width*.9,box.y+200);
      await page.mouse.down();
      await page.mouse.move(box.x+box.width*.1,box.y+200,{steps:6});
      await page.mouse.up();
      await pixel('255,0,0,255');
      await live.click();
      await pixel('0,255,0,255');
      await launch('Red Screen');
      await page.fill('#extra-value','blue');
      await page.click('#intent button');
      await pixel('0,0,255,255');
      console.log('Verified color gestures and intent extras');
      for (const name of ['Motion Test','System Check']) {
        await launch(name);
        if(name==='System Check'){
          const tabs=page.locator('#app-tabs button');
          assert.deepEqual(await tabs.allTextContents(),['GPU','Metal','Sensors','GPS','Motion','Video','Effects','Pixels']);
          for(const [title,expected] of [['GPU','Run'],['Metal','Metal Check'],['Sensors','Accelerometer'],
                  ['GPS','Position hidden'],['Video','Run'],['Effects','Run: each effect'],['Pixels','Pixel Check']]){
            await tabs.filter({hasText:title}).click();
            await page.locator('#app-tabs [aria-pressed=true]').filter({hasText:title}).waitFor();
            await detail.getByText(expected).first().waitFor();
            if(title==='Video'){
              await page.waitForFunction(()=>document.querySelector('#guest-video').currentTime>1);
              await detail.getByText(/readyForDisplay 1/).first().waitFor();
            }
          }
          await tabs.filter({hasText:'Motion'}).click();
          console.log('Verified eight System Check tabs and playback of the bundled MP4');
        }
        await detail.getByText('K40',{exact:true}).waitFor();
        await page.focus('#roll');
        await page.keyboard.press('ArrowRight');
        await detail.getByText(/roll\s+\+5\.0/).waitFor();
        await page.keyboard.press('End');
        await detail.getByText(/roll\s+\+180\.0/).waitFor();
        await detail.getByText('K40',{exact:true}).waitFor({state:'hidden'});
        const frame=await live.boundingBox();
        await page.mouse.click(frame.x+frame.width/2,frame.y+frame.height/4);
        await detail.getByText('K40',{exact:true}).waitFor();
        console.log('Verified simulated tilt and recenter in '+name);
      }
      for (const [name,expected] of [['Click Counter','Increase counter'],['DadosD','Cpf:'],
        ['Box Breathing','Before you start'],['Signboard','Long-press to edit'],['Heading Calculator','TAS'],
        ['GPU Check','Run again'],['Sensor Check','Accelerometer'],['CPU Cores','Multicore load'],['Term','Session 1']]) {
        await launch(name);
        await detail.getByText(expected).first().waitFor();
        if(name==='Term'){
          await live.focus();
          await page.keyboard.type('echo hello');
          await page.keyboard.press('Enter');
          await detail.getByText('hello',{exact:true}).waitFor();
        }
        if(name==='CPU Cores'){
          await page.locator('#app-tabs button').filter({hasText:'RAM'}).click();
          await page.locator('#app-tabs [aria-pressed=true]').filter({hasText:'RAM'}).waitFor();
        }
        console.log('Verified native launch in Surface for '+name);
      }
    }
    assert.deepEqual(errors,[]);
    console.log('Workspace passed real batch frames, inspector, comments, navigation, search, profiles and mobile creation');
  } finally {
    await browser?.close();
    if(child.exitCode===null){const done=once(child,'exit');child.kill();await done;}
    fs.rmSync(dir,{recursive:true,force:true});
  }
}
run().catch(e=>{console.error(e);process.exitCode=1;});
