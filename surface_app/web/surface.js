'use strict';
const $ = selector => document.querySelector(selector);
const node = (tag, text) => Object.assign(document.createElement(tag), {textContent:text});
const button = (label, fn) => Object.assign(node('button',label), {onclick:fn});
const canvas = $('canvas'), ctx = canvas.getContext('2d');
const key = $('meta[name=access]');
let token = key.content;
key.remove();
let entries = [], selected = '', native = false, tab = 'design', picture, previousList, errorTimer;
let revision = null, busy = false, generation = 0, lastSetup = '';

const current = () => entries.find(x => x.path === selected);

async function request(path, data, method) {
  const response = await fetch('/v1/'+path, {
    method:method || (data ? 'POST':'GET'),
    headers:{Authorization:'Bearer '+token,'Content-Type':data instanceof Blob?'application/octet-stream':'application/json'},
    body:data instanceof Blob?data:data && JSON.stringify(data)
  });
  if (!response.ok) {
    if (response.status === 401 && !$('#connect').open) $('#connect').showModal();
    throw Error((await response.json()).error || 'Request failed');
  }
  return response.headers.get('content-type').match(/^(image|video)\//) ? response.blob() : response.json();
}

function alertUser(error) {
  const toast = $('#toast');
  toast.textContent = error.message;
  toast.hidden = false;
  clearTimeout(errorTimer);
  errorTimer = setTimeout(() => toast.hidden = true, 4000);
}

function setup(sample, problem) {
  const stale = sample && Date.now()/1000 - sample.updated > 120;
  const signature = JSON.stringify([sample,problem,stale]);
  if (signature === lastSetup) return;
  lastSetup = signature;
  const stages = {
    extract:['Extracting iOS '+(sample?.version || ''),'Reading the cached firmware.'],
    cloud:['Preparing the iPhone','Restoring the temporary cloudOS guest.'],
    patch:['Preparing the system','Applying the selected guest configuration.'],
    restore:['Restoring iOS','Keep the external drive connected.'],
    install:['Installing iOS','Check the Mac for a disk mount approval. First boot follows installation.'],
    boot:['Starting iOS','Waiting for the iPhone display to respond.'],
    failed:['iPhone setup stopped','Review the installation log before retrying.']
  };
  const [title, hint] = stages[sample?.stage] || ['No simulators open',problem || 'Connect a device or open a local example.'];
  $('#headline').textContent = title;
  $('#hint').textContent = hint;
  const progress = $('#progress');
  progress.replaceChildren();
  if (sample?.stage === 'install' && sample.disk_bytes) {
    const label = sample.finalizing ? 'Finalizing installation' : sample.app_mounted && sample.os_mounted ? 'Installing system files' :
      sample.image_bytes ? 'Preparing system images' : 'Mounting the saved disk';
    const gb = n => (n / 1e9).toFixed(2) + ' GB';
    $('#hint').textContent = sample.finalizing ? 'The guest is being prepared for first boot.' : sample.app_mounted && sample.os_mounted ?
      'Both system images are mounted. First boot follows installation.' :
      sample.image_bytes ? 'Preparing system images from the local restore.' : 'Check the Mac for a disk mount approval.';
    const size=sample.image_bytes&&!sample.os_mounted ? gb(sample.image_bytes)+' system image' :
      gb(sample.disk_bytes)+' allocated on the working disk';
    progress.append(node('strong',label),node('small',size));
  }
  if (sample?.stage === 'extract') {
    if (sample.total > 0) {
      const bar = document.createElement('progress');
      bar.max = sample.total;
      bar.value = sample.written;
      bar.setAttribute('aria-label','Firmware extraction');
      progress.append(bar);
    }
    const gb = n => (n/1e9).toFixed(2)+' GB';
    const remaining = Math.ceil(sample.eta/60);
    const estimate = sample.eta > 0 ? (stale ? 'Last estimate · ' : 'About ')+remaining+' min left' : 'Measuring speed';
    progress.append(node('strong',estimate),node('small',gb(sample.written)+(sample.total?' of '+gb(sample.total):'')));
  }
}

function fit() {
  if (!current()) return;
  const stage = $('#stage');
  const scale = native ? 1/devicePixelRatio :
    Math.max(.05,Math.min((stage.clientWidth-66)/canvas.width,(stage.clientHeight-66)/canvas.height,1120/canvas.height,1));
  canvas.style.width = canvas.width*scale+'px';
  canvas.style.height = canvas.height*scale+'px';
  $('.phone').classList.toggle('native',native);
  $('#fit').setAttribute('aria-pressed',String(!native));
  $('#pixels').setAttribute('aria-pressed',String(native));
  placeVideo();
}
new ResizeObserver(fit).observe($('#stage'));

function paint(scene, target=canvas, width=scene.width) {
  const ctx = target.getContext('2d');
  target.width = width;
  target.height = Math.round(scene.height * width/scene.width);
  ctx.scale(width/scene.width,width/scene.width);
  ctx.fillStyle = 'white';
  ctx.fillRect(0,0,scene.width,scene.height);
  for (const item of scene.nodes) {
    if (!item.visible) continue;
    const {x,y,w,h} = item.frame;
    ctx.save();
    ctx.beginPath();
    if (item.polygon) {
      for (const [a,b] of item.polygon) ctx.lineTo(a,b);
      ctx.closePath();
    } else ctx.roundRect(x,y,w,h,item.radius);
    ctx.clip();
    if (item.background) {
      ctx.fillStyle = item.background;
      ctx.fill();
    }
    if (item.stroke || item.focused) {
      ctx.lineWidth = item.focused ? 4 : item.stroke*2;
      ctx.strokeStyle = item.focused ? '#2357d7' : item.border;
      ctx.stroke();
    }
    const centered = item.center || item.role === 'Button';
    ctx.font = (centered || item.size >= 20 ? '600 ':'400 ')+item.size+'px system-ui';
    if (item.mono) ctx.font=item.size+'px ui-monospace,monospace';
    ctx.fillStyle = item.color;
    ctx.textAlign = centered ? 'center' : 'left';
    ctx.textBaseline = 'middle';
    ctx.fillText(item.label, x+(centered?w/2:12), y+h/2,Math.max(1,w-20));
    ctx.restore();
  }
}

async function updateFrame() {
  const row = current(), id = generation;
  if (busy || !row || document.hidden) return;
  busy = true;
  try {
    const live = row.native?.gpu?.active;
    if (row.sim && !row.package && !live) {
      if (revision === row.revision) return;
      const scene = await request(row.path+'/stamps');
      if (generation !== id) return;
      mediaBox=scene.nodes.find(n=>n.name==='media-slot')?.frame;
      paint(scene);
      revision = row.revision;
    } else {
      const blob = live ? await request(row.path+'/gpu-frame',{}) : await request(row.path+'/screenshot.png');
      if (live) {
        revision = null;
        if (!(blob instanceof Blob)) {
          if (!blob.active) await refresh();
          return;
        }
      }
      const image = await createImageBitmap(blob);
      try {
        if (generation !== id) return;
        picture = blob;
        canvas.width = image.width;
        canvas.height = image.height;
        ctx.drawImage(image,0,0);
      } finally { image.close(); }
    }
    $('#resolution').textContent = canvas.width+' × '+canvas.height;
    fit();
  } catch (e) { if (generation === id) alertUser(e); }
  finally { busy = false; }
}

const video = $('#guest-video');
let movieId='', mediaBox, lastSecond=-1;
function placeVideo() {
  if (!mediaBox || video.hidden) return;
  const {x,y,w,h}=mediaBox, scale=canvas.clientWidth/canvas.width;
  Object.assign(video.style,{left:canvas.offsetLeft+x*scale+'px',top:canvas.offsetTop+y*scale+'px',
    width:w*scale+'px',height:h*scale+'px'});
}
async function media(row) {
  const id=row?.native?.media ? row.path+'/'+row.native.media.epoch : '';
  if (id===movieId) return;
  movieId=id;
  video.hidden=true;
  video.pause();
  if (video.src) URL.revokeObjectURL(video.src);
  video.removeAttribute('src');
  if (!id) return;
  const file=await request(row.path+'/media.mp4');
  if (id!==movieId) return;
  video.src=URL.createObjectURL(file);
  lastSecond=-1;
  video.hidden=false;
  placeVideo();
  await video.play().catch(()=>{}); // Playback controls remain available.
}
video.ontimeupdate=()=>{
  const second=Math.floor(video.currentTime);
  if (!movieId || video.hidden || !video.videoWidth || second===lastSecond || second>20) return;
  lastSecond=second;
  action({type:'playback',ms:Math.round(video.currentTime*1000),width:video.videoWidth,
    height:video.videoHeight,playing:!video.paused});
};
function nativeControls(row) {
  const app=row?.native, tabs=$('#app-tabs'), labels=app?.tabs||[];
  tabs.hidden=!labels.length;
  if (tabs.dataset.labels!==JSON.stringify(labels)) {
    tabs.dataset.labels=JSON.stringify(labels);
    tabs.replaceChildren(...labels.map((name,index)=>button(name,()=>action({type:'tab',index}))));
  }
  [...tabs.children].forEach((el,i)=>el.setAttribute('aria-pressed',String(i===app?.selected)));
  $('#guest-back').hidden=!app?.back;
  $('#advance').hidden=$('#advance5').hidden=!app?.advance;
  const note=app?.terminal ? 'Surface guest console · Click the screen and type help · No host access' :
    app?.engine.includes('SwiftUI') ? 'View previews · Live readings unavailable' :
    app?.gpu && (!labels.length || labels[app.selected]==='GPU') ?
    (app.gpu.renderer ? app.gpu.renderer+' · '+app.gpu.draws+' draws · '+app.gpu.readbacks+' readbacks · Virtual timing' : 'Metal enabled · Run to check the GPU') :
    app?.platform==='iOS' && (labels.length || app.motion || app.table) ?
    'Virtual device · Simulated inputs · Hardware scores unavailable' : '';
  $('#guest-note').textContent=note;
  $('#guest-tools').hidden=!app?.back&&!app?.advance&&!note;
  $('#intent').hidden=!app?.intent;
  $('#motion').hidden=!app?.motion;
  $('#roll').value=app?.roll||0;
  $('#degrees').textContent=$('#roll').value+'°';
  media(row).catch(alertUser);
}
$('#guest-back').onclick=()=>action({type:'back'});
$('#advance').onclick=()=>action({type:'advance',ms:1000});
$('#advance5').onclick=()=>action({type:'advance',ms:5000});

function pick(path) {
  selected = path;
  generation++;
  revision = picture = null;
  const row = current();
  $('.phone').classList.toggle('on', !!row);
  $('#viewer').hidden = !row;
  $('#board').hidden = !!row;
  $('#title').textContent = row?.name || '';
  nativeControls(row);
  $('#resolution').textContent = '';
  ctx.clearRect(0,0,canvas.width,canvas.height);
  highlight = null;
  tab = 'design';
  drawWorkspace();
  renderPanel().catch(alertUser);
  updateFrame();
}

async function refresh() {
  if (!token) return;
  const [hardware, virtual] = await Promise.all([request('devices'),request('sessions')]);
  entries = [
    ...hardware.devices.map(d => ({...d,path:'devices/'+encodeURIComponent(d.id),name:d.name || d.model})),
    ...virtual.sessions.map((s,i) => ({...s,sim:true,path:'sessions/'+s.id,name:s.label || s.name+' '+(i+1)}))
  ];
  renderIPhone(hardware.ios_host);
  $('#setup').hidden = !hardware.ios_setup?.stage && !hardware.problem;
  setup(hardware.ios_setup, hardware.problem);
  if (selected && !current()) pick('');
  const description = JSON.stringify(entries);
  if (previousList !== description) {
    previousList = description;
    nativeControls(current());
    drawWorkspace();
    if (tab === 'design' && current()) renderPanel().catch(alertUser);
  }
  $('#state').textContent = 'Local server connected';
  $('footer').classList.add('online');
}

async function poll() {
  try { await refresh(); }
  catch (e) {
    $('footer').classList.remove('online');
    $('#state').textContent = 'Server unavailable';
  } finally { setTimeout(poll,1200); }
}
async function frames() {
  await updateFrame();
  setTimeout(frames,current()?.native?.gpu?.active ? 16 : current()?.package ? 110 : 500);
}

let pendingInput=Promise.resolve();
function action(data) {
  const id=generation;
  if (!current()?.package && !current()?.native) return sendAction(data);
  pendingInput=pendingInput.then(()=>generation===id && sendAction(data));
  return pendingInput;
}
async function sendAction(data) {
  const row = current();
  if (!row) return;
  try {
    const result = await request(row.path+'/actions',data);
    if (!result.ok) throw Error(result.detail);
    if (row.sim) {
      await refresh();
      if (tab==='design') await renderPanel();
    }
    await updateFrame();
  } catch (e) { alertUser(e); }
}

let start;
function point(event) {
  const box = canvas.getBoundingClientRect();
  return [Math.round((event.clientX-box.left)*canvas.width/box.width),
          Math.round((event.clientY-box.top)*canvas.height/box.height)];
}
canvas.onpointerdown = event => {
  canvas.focus();
  canvas.setPointerCapture(event.pointerId);
  start = {xy:point(event),time:Date.now(),gen:generation};
};
canvas.onpointercancel = () => {start = null;};
canvas.onpointerup = event => {
  if (!start || start.gen !== generation) return;
  const [x,y] = start.xy, [u,v] = point(event), ms = Date.now()-start.time;
  start = null;
  if (Math.hypot(x-u,y-v)>12) {
    action(current().sim&&!current().package&&!current().native?.swipe?{type:'scroll',dy:y-v}:{type:'swipe',from:[x,y],to:[u,v],ms:Math.min(3000,Math.max(100,ms))});
  } else action({type:ms>600?'long_press':'tap',x,y});
};
canvas.addEventListener('paste', e=>{
  if (!current()?.package && !current()?.native) return;
  e.preventDefault();
  action({type:'type',text:e.clipboardData.getData('text/plain')});
});
canvas.onkeydown = e => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const key = {Backspace:'backspace',Enter:'enter',Escape:'back'}[e.key];
  if (!key && e.key.length!==1) return;
  e.preventDefault();
  action(key ? {type:key} : {type:'type',text:e.key});
};

$('#intent').onsubmit=e=>{
  e.preventDefault();
  action({type:'intent',extras:{[$('#extra-name').value]:$('#extra-value').value}});
};
$('#roll').oninput=e=>{$('#degrees').textContent=e.target.value+'°';};
$('#roll').onchange=e=>action({type:'tilt',roll:Number(e.target.value)});
$('#pixels').onclick=()=>{native=true;fit();};
$('#fit').onclick=()=>{native=false;fit();};
$('#save').onclick=async()=>{
  const row=current();
  if (!row) return;
  const data=row.sim&&!row.package?await new Promise(resolve=>canvas.toBlob(resolve)):picture;
  if (!data) return;
  const a=document.createElement('a');
  a.href=URL.createObjectURL(data);
  a.download=row.name+'.png';
  a.click();
  setTimeout(()=>URL.revokeObjectURL(a.href),5000);
};
$('#connect form').onsubmit=async e=>{
  e.preventDefault();token=$('#token').value;
  try {await refresh();$('#token').value='';$('#connect').close();}
  catch(error){token='';$('#connect p').textContent=error.message;}
};
if (!token) $('#connect').showModal();

