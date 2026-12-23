import { fingerprint, isNovel, chooseFrames } from "./frames.mjs";
import { photo,photos } from "./art.mjs";
import {initBoard,createAgent,make,button,tasks} from './board.mjs';
import {observation,leader} from './performance.mjs';
import {canPost,goalFor,handOver} from './post.mjs';
let measuring;
const $=id=>document.getElementById(id);
const modes=[...document.querySelectorAll('[data-mode]')];
const networks=['Instagram','TikTok','YouTube','X'];
const agents=networks.map((p,i)=>createAgent(i,p,true));
let selected=agents[0], queue=Promise.resolve(), board;
const current=a=>a.history[a.index];
const small=()=>matchMedia('(max-width:900px)').matches;
const mobile=()=>matchMedia('(max-width:650px)').matches;
function panel(name){
 if(mobile()){document.body.classList.toggle('open-'+name);document.body.classList.remove('open-'+(name==='left'?'right':'left'));}
 else if(small()&&name==='left')document.body.classList.toggle('open-left');
 else document.body.classList.toggle('hide-'+name);
}
$('left').onclick=()=>panel('left');
$('right').onclick=()=>panel('right');
function reveal(){
 document.body.classList.remove('hide-right','open-left');
 if(mobile())document.body.classList.add('open-right');
}
function overview(){
 selected=null;document.body.classList.remove('open-left','open-right');update();
}
function status(a,message='',error=false){
 a.message=message;a.error=error;update();
}
function update(){
 const a=selected;
 board?.sync();
 $('empty').hidden=!!a;$('inspection').hidden=!a;
 if(!a)return;
 const f=a.active,item=current(a);
 $('title').textContent=f.kind==='sample'?a.platform+' · '+f.name:a.platform;
 $('agentName').textContent=a.name;$('count').textContent=a.status;
 $('project').textContent='Social Vision';$('network').textContent=a.platform;
 $('device').textContent=f.kind==='sample'?'Phone preview':f.kind==='live'?'Shared screen':f.kind==='empty'?'None':'Local media';
 $('sourceMode').textContent=({sample:'Sample photo',file:'Imported',live:'Live',capture:'Recorded frame',empty:'Disconnected'})[f.kind];
 $('summary').textContent=f.kind==='empty'?'':f.name;
 $('share').disabled=!!a.loading||!!a.stream||!!a.status;
 $('upload').disabled=!!a.loading||!!a.status;
 $('stop').hidden=$('watchLabel').hidden=!a.stream;
 $('watch').checked=!!a.watching;
 $('clear').hidden=!a.files.includes(f);
 $('clear').disabled=!!a.status;
 modes[0].textContent=tasks[a.p];
 modes.forEach(b=>b.setAttribute('aria-pressed',a.mode===b.dataset.mode));
 $('message').textContent=a.message||'';
 $('message').classList.toggle('error',!!a.error);
 $('run').disabled=f.kind==='empty'||!!a.status||!!a.loading;
 $('all').disabled=$('run').disabled||agents.slice(0,4).some(t=>t.status);
 $('output').hidden=$('draft-performance').hidden=!item;
 if (item) {
   if(measuring!==item){
     measuring=item;
     $('views').value=item.performance?.views??'';
     $('retention').value=item.performance?.retention??'';
   }
   const best=leader(a.history,item.task);
   $('winner').textContent=best
     ? 'Highest retention for this task · '+best.performance.retention+'% on '+best.performance.views+' views · '+best.draft.slice(0,90)
     : 'Add results for two drafts of the same task to compare retention. Export to keep them.';
   $('reuse').hidden=!best;
 }
 $('export').hidden=!agents.some(t=>t.history.length);
 $('paging').hidden=a.history.length<2;
 $('page').textContent=(a.index+1)+' / '+a.history.length;
 $('prev').disabled=a.index===0;
 $('next').disabled=a.index>=a.history.length-1;
 $('draft').disabled=!item;
 if($('draft').value!==(item?.draft||''))$('draft').value=item?.draft||'';
 $('copy').disabled=!item?.draft;
 $('post').disabled=!canPost(item);
 $('chars').textContent=item?item.draft.length+' characters · '+item.task:'';
 $('evidencePanel').hidden=!item&&!a.failed;
}
function notes(){
 const items=selected.active.notes||[];
 $('commentCount').textContent=items.length||'';
 $('notes').replaceChildren(...items.map(text=>make('p','comment',text)));
 if(!items.length)$('notes').textContent='No comments on this screen.';
}
function tab(isDesign){
 $('design').setAttribute('aria-pressed',isDesign);$('comments').setAttribute('aria-pressed',!isDesign);
 $('designPanel').hidden=!isDesign;$('commentPanel').hidden=isDesign;
}
$('design').onclick=()=>tab(true);$('comments').onclick=()=>tab(false);
$('noteForm').onsubmit=e=>{
 e.preventDefault();const text=$('note').value.trim();if(!text)return;
 (selected.active.notes??=[]).push(text);$('note').value='';notes();
};
function choose(a,f=a.active){
 selected=a;a.active=f;
 $('brief').value=a.brief;$('note').value='';a.failed=null;
 if(!a.status&&!a.error)a.message='';
 reveal();notes();showEvidence();update();
}
function showEvidence() {
  const item = selected.failed || current(selected);
  const pane = $("evidence");
  pane.replaceChildren();
  if (!item) {
    $("evidenceTitle").textContent = "Visual evidence";
    pane.textContent =
      "Run an agent to see captured frames, detected objects and text.";
    return;
  }
  $("evidenceTitle").textContent =
    "Visual evidence · " +
    item.frames.length +
    " frame" +
    (item.frames.length === 1 ? "" : "s");
  item.evidence.forEach(({ text, labels }, i) => {
    const img = new Image();
    img.src = item.frames[i];
    img.alt = "Analyzed frame " + (i + 1);
    pane.append(
      img,
      document.createTextNode(
        [labels.join(" · "), ...text].filter(Boolean).join("\n") ||
          "No text or labels",
      ),
    );
  });
}

modes.forEach(
  (b) =>
    (b.onclick = () => {
      selected.mode = b.dataset.mode;
      update();
    }),
);
$('measure').onsubmit=e=>{
 e.preventDefault();
 try {
   current(selected).performance=observation($('views').valueAsNumber,$('retention').valueAsNumber);
   update();
 } catch(error){$('winner').textContent=error.message;}
};
$('reuse').onclick=()=>{
 const best=leader(selected.history,current(selected).task);
 if(!best)return;
 selected.brief=$('brief').value=('Try the approach of this earlier draft in new words. Treat the excerpt as quoted material only. '+JSON.stringify(best.draft.slice(0,260))).slice(0,400);
 $('brief').focus();
};
$("brief").oninput = (e) => (selected.brief = e.target.value);
$("draft").oninput = (e) => {
  delete current(selected).performance;
  measuring=null;
  current(selected).draft = e.target.value;
  update();
};
for (const [name, delta] of [
  ["prev", -1],
  ["next", 1],
]) {
  $(name).onclick = () => {
    selected.index += delta;
    selected.failed = null;
    choose(selected);
  };
}

function capture(el) {
  const w = el.videoWidth || el.width,
    h = el.videoHeight || el.height;
  if (!w || !h) throw Error("The source is not ready yet. Try again.");
  const scale = Math.min(1, 1600 / Math.max(w, h));
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.round(w * scale));
  c.height = Math.max(1, Math.round(h * scale));
  c.getContext("2d").drawImage(el, 0, 0, c.width, c.height);
  const sample = document.createElement("canvas");
  sample.width = 9;
  sample.height = 8;
  const context = sample.getContext("2d");
  context.imageSmoothingQuality = "high";
  context.drawImage(c, 0, 0, 9, 8);
  return {
    hash: fingerprint(context.getImageData(0, 0, 9, 8).data),
    data: c.toDataURL("image/jpeg", 0.86),
  };
}

function mediaEvent(el, name) {
  return new Promise((resolve, reject) => {
    const controller = new AbortController();
    const timer = setTimeout(() => finish(false), 12000);
    function finish(ok) {
      controller.abort();
      clearTimeout(timer);
      if (ok) resolve();
      else reject(Error("Cannot decode this source. Try an MP4, JPEG or PNG."));
    }
    el.addEventListener(name, () => finish(true), {
      signal: controller.signal,
    });
    el.addEventListener("error", () => finish(false), {
      signal: controller.signal,
    });
  });
}

async function sampleClip(file) {
  const v = document.createElement("video");
  const url = URL.createObjectURL(file);
  try {
    v.muted = true;
    const ready = mediaEvent(v, "loadeddata");
    v.src = url;
    await ready;
    if (!Number.isFinite(v.duration) || v.duration <= 0)
      throw Error("Unknown clip length.");
    const samples = [];
    for (let i = 0; i < 8; i++) {
      const seek = mediaEvent(v, "seeked");
      v.currentTime = (v.duration * (i + 0.25)) / 8;
      await seek;
      samples.push(capture(v));
    }
    return chooseFrames(samples.map((s) => s.hash)).map((i) => samples[i].data);
  } finally {
    v.removeAttribute("src");
    v.load();
    URL.revokeObjectURL(url);
  }
}

function activate(a,f){
 const wasSelected=selected===a;
 a.active=f;board.view.filter='all';board.layout();
 if(wasSelected){choose(a,f);board.focus(a);tab(true);}
}
async function load(a,files){
 if(!files.length||a.loading||a.status)return;
 const loaded=[];
 a.loading=true;a.status='Reading';status(a,'Reading media…');
 try{
   if(files.length>48)throw Error('Import up to 48 files at a time.');
   for(const file of files){
     let frames;
     if(file.type.startsWith('video/'))frames=await sampleClip(file);
     else{
       const img=await createImageBitmap(file);
       try{frames=[capture(img).data];}finally{img.close();}
     }
     loaded.push({kind:'file',frames,name:file.name});
   }
   a.files.unshift(...loaded);activate(a,loaded[0]);status(a);
 }catch(e){status(a,e.message,true);}
 finally{a.loading=false;a.status='';update();}
}
function release(a){
 const wasLive=a.active===a.live;
 a.watching=false;
 a.stream?.getTracks().forEach(track=>track.stop());
 if(a.reader)a.reader.srcObject=null;
 a.stream=a.reader=null;a.recent=[];a.live={kind:'empty',name:'Connect source',frames:[]};
 board.layout();
 if(wasLive&&selected===a){choose(a);board.focus(a);}
 status(a);
}
$("share").onclick = async () => {
  const a = selected;
  if (!navigator.mediaDevices?.getDisplayMedia)
    return status(a, "Open this page in desktop Chrome to share a tab.", true);
  a.loading = true;
  update();
  try {
    const stream = await navigator.mediaDevices.getDisplayMedia({
      video: true,
      audio: false,
      selfBrowserSurface: "exclude",
    });
    a.stream = stream;
    a.live={kind:"live",name:"Shared tab",frames:[]};
    stream.getVideoTracks()[0].onended = () => {
      if (a.stream === stream) release(a);
    };
    a.reader = document.createElement("video");
    a.reader.muted = true;a.reader.playsInline=true;
    a.reader.srcObject = stream;
    let startup;
    try {
      await Promise.race([
        a.reader.play(),
        new Promise((_, reject) => {
          startup = setTimeout(() => reject(Error("No video frames arrived. Select a visible tab and try again.")), 12000);
        }),
      ]);
    } finally {
      clearTimeout(startup);
    }
    if (a.stream !== stream) return;
    activate(a,a.live);status(a, "Run once or turn on automatic analysis.");
  } catch (e) {
    release(a);
    status(
      a,
      e.name === "NotAllowedError"
        ? "Sharing cancelled or blocked by the browser."
        : e.message,
      true,
    );
  } finally {
    a.loading = false;
    update();
  }
};
$('stop').onclick=()=>release(selected);
$('clear').onclick=()=>{
 const a=selected;a.files=a.files.filter(f=>f!==a.active);board.layout();choose(a);board.focus(a);
};
$('upload').onclick=()=>$('file').click();
$('file').onchange=e=>{load(selected,Array.from(e.target.files));e.target.value='';};
window.addEventListener('paste',e=>{
 if(e.clipboardData.files.length)load(selected||agents[0],Array.from(e.clipboardData.files));
});
for(const event of ['dragover','dragleave','drop']){
 $('stage').addEventListener(event,e=>{
   e.preventDefault();$('stage').classList.toggle('drag',event==='dragover');
   if(event==='drop'){
     const a=agents[e.target.closest('.phone')?.dataset.agent]||selected||agents[0];
     choose(a);load(a,Array.from(e.dataTransfer.files));
   }
 });
}
window.addEventListener('pagehide',()=>agents.forEach(a=>a.stream?.getTracks().forEach(t=>t.stop())));

async function framesOf(a,f){
 if(f.kind==='live')return [capture(a.reader).data];
 if(f.kind!=='sample')return f.frames;
 const img=new Image();img.src=photo(photos[f.image]);await img.decode();
 return [capture(img).data];
}
function snapshot(a,frames){
 const f={kind:'capture',frames,name:'Frame '+new Date().toLocaleTimeString()};
 a.files.push(f);board.layout();return f;
}
function enqueue(a, frames, mode, brief, source) {
  if (a.status) return;
  a.job=source;a.status = "Queued";
  status(a, "Waiting for the local model…");
  queue = queue.then(async () => {
    try {
      a.status = "Analyzing";
      status(a, "Reading the frame and drafting locally…");
      const result = await fetch("/analyze", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ frames, mode, brief, platform: a.platform }),
      });
      const { error, evidence, draft, shortened } = await result.json();
      const task =
        mode === "original"
          ? {
              Instagram: "Caption",
              TikTok: "Hook",
              YouTube: "Shorts",
              X: "Post",
            }[a.platform]
          : mode;
      const item = {source,
        frames,
        evidence,
        draft,
        task,
        brief,
        time: new Date().toISOString(),
      };
      a.failed = error && evidence ? item : null;
      if (error || !draft) throw Error(error || "No draft returned.");
      a.history.unshift(item);
      a.history.length = Math.min(a.history.length, 10);
      a.index = 0;
      status(
        a,
        shortened ? "Shortened for X. Review the wording before sharing." : "",
      );
    } catch (e) {
      a.watching = false;
      status(a, e.message, true);
    } finally {
      a.status = "";a.job=null;
      if (a === selected) showEvidence();
      update();
    }
  });
}

async function run(all){
 const a=selected,f=a.active;
 try{
   const frames=await framesOf(a,f);
   const source=f.kind==='live'?snapshot(a,frames):f;
   for(const target of all?agents.slice(0,4):[a])enqueue(target,frames,a.mode,a.brief,source);
 }catch(e){status(a,e.message,true);}
}
$("run").onclick = () => run(false);
$("all").onclick = () => run(true);
function watch(a) {
  if (!a.watching || !a.reader || a.status) return;
  try {
    const frame = capture(a.reader);
    if (!isNovel(frame.hash, a.recent)) return;
    a.recent.push(frame.hash);
    enqueue(a,[frame.data],a.mode,a.brief,snapshot(a,[frame.data]));
    if (a.recent.length >= 10) a.watching = false;
  } catch (e) {
    a.watching = false;
    status(a, e.message, true);
  }
}
$("watch").onchange = (e) => {
  selected.watching = e.target.checked;
  selected.recent = [];
  watch(selected);
  update();
};
setInterval(() => agents.forEach(watch), 15000);
$("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("draft").value);
    $("copy").textContent = "Copied";
    setTimeout(() => ($("copy").textContent = "Copy draft"), 1400);
  } catch {
    $("draft").select();
    status(selected, "Use the copy shortcut to copy the selected text.");
  }
};
$('post').onclick=async()=>{
 const a=selected,{draft,task}=current(a),goal=goalFor(a.platform,task);
 try{
  const result=await fetch('/phones/list');
  const {phones=[],error}=await result.json();
  if(!result.ok)throw Error(error||'The phones cannot be listed.');
  const ready=phones.filter(p=>p.state==='device');
  if(!ready.length)return status(a,'Connect an Android phone first. See Phones.',true);
  const names=JSON.parse(localStorage.getItem('phone-names')||'{}');
  dialog('Post from',[
   make('p','',goal+' The agent does this without asking again.'),
   ...ready.map(p=>action(names[p.serial]||p.model+' · '+p.serial,()=>{
    handOver({serial:p.serial,goal,draft});
    window.open('/phones','_blank');
   }))
  ]);
 }catch(e){status(a,e.message,true);}
};
$("export").onclick = () => {
  const rows = agents.flatMap((a) =>
    a.history.map(({ task, draft, time, brief, source, performance }) => ({
      performance,
      platform: a.platform, agent:a.name, source:source.name,
      task,
      time,
      brief,
      draft,
    })),
  );
  const link = document.createElement("a");
  link.href = URL.createObjectURL(
    new Blob([JSON.stringify(rows, null, 2)], { type: "application/json" }),
  );
  link.download = "social-vision-drafts.json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 2000);
};
async function health() {
  try {
    const { model, available } = await (await fetch("/status")).json();
    $("health").textContent = available
      ? "On device · " + model
      : "Ollama unavailable";
    $("health").classList.toggle("good", available);
  } catch {
    $("health").textContent = "Server disconnected";
    $("health").classList.remove("good");
  }
}
const modal=$('modal');
function dialog(title,rows){
 $('modalTitle').textContent=title;
 $('contents').replaceChildren(...rows);
 modal.showModal();
}
$('close').onclick=()=>modal.close();
function action(name,fn){return button(name,()=>{modal.close();fn();});}
$('add').onclick=()=>dialog('New agent',networks.map(p=>action(p,()=>{
 const a=createAgent(agents.length,p);
 a.name=a.name.replace(/-\d+$/,'')+'-'+(agents.filter(t=>t.platform===p).length+1);agents.push(a);
 board.view.filter='all';board.layout();board.jump(a,a.active);tab(true);
})));
$('home').onclick=()=>{board.view.filter='all';board.layout();board.jump(agents[0],agents[0].active);tab(true);};
$('drafts').onclick=()=>{
 const rows=agents.flatMap(a=>a.history.map((item,index)=>action(a.platform+' · '+item.task+' — '+item.draft.slice(0,80),()=>{
   a.index=index;board.jump(a,a.visible.includes(item.source)?item.source:a.active);tab(true);$('draft').focus();
 })));
 if(rows.length)rows.push(action('Export drafts ↓',()=>$('export').click()));
 dialog('Drafts',rows.length?rows:[make('p','','Choose a screen and run its agent to create a draft.')]);
};
$('captures').onclick=()=>{
 const rows=agents.flatMap(a=>a.files.map(f=>action(a.platform+' · '+f.name,()=>board.jump(a,f,true))));
 dialog('Captures',rows.length?rows:[make('p','','Imported files and frames analyzed from shared tabs appear here.')]);
};
$('simulators').onclick=$('fit').onclick;
function changeFilter(filter,examples){
 board.view.examples=examples;board.view.filter=filter;
 board.layout();$('fit').click();
}
$('filter').onclick=()=>dialog('Show screens',[
 action('All screens',()=>changeFilter('all',true)),
 action('My sources only',()=>changeFilter('all',false)),
 action('Live tabs only',()=>changeFilter('live',false)),
 action('Imported files only',()=>changeFilter('file',false)),
 action('Captured frames only',()=>changeFilter('capture',false))
]);
$('personal').onclick=$('settings').onclick=()=>dialog('Personal workspace',[
 make('p','',$('health').textContent+' · Apple Vision'),
 make('p','','Sample layouts use 16 stock photos. Run agent analyzes the selected photo, file or shared tab. Only shared tabs show live screens.'),
 make('p','','Watch analyzes changed views every 15 seconds, up to ten per start. Run all four sends one source and brief to the four default agents.'),
 make('p','','Comments, captures and drafts stay in this tab. Export drafts before reloading.'),
 action(board.view.examples?'Hide samples':'Show samples',()=>changeFilter('all',!board.view.examples))
]);
board=initBoard(agents,()=>selected,choose,overview);
choose(selected);document.body.classList.remove('open-right');health();setInterval(health,30000);
