'use strict';

const paths = {
  home:'M3 10 12 3l9 7v11h-6v-7H9v7H3Z',
  phone:'M7 2h10q2 0 2 2v16q0 2-2 2H7q-2 0-2-2V4q0-2 2-2M10 19h4',
  box:'M3 8h18v12H3ZM3 8l2-5h14l2 5M9 12h6',
  video:'M2 6h13v12H2ZM15 10l7-4v12l-7-4',
  settings:'M12 2 21 7v10l-9 5-9-5V7ZM16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0',
  grid:'M3 3h7v7H3ZM14 3h7v7h-7ZM3 14h7v7H3ZM14 14h7v7h-7Z',
  filter:'M3 4h18l-7 9v8l-4-2v-6Z',
  search:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6',
  left:'M3 4h18v16H3ZM9 4v16',right:'M3 4h18v16H3ZM15 4v16',
  down:'M7 10l5 5 5-5'
};
function icon(key) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  svg.setAttribute('viewBox','0 0 24 24');
  svg.setAttribute('aria-hidden','true');
  const line = document.createElementNS(svg.namespaceURI,'path');
  line.setAttribute('d',paths[key]);
  svg.append(line);
  return svg;
}
for (const el of document.querySelectorAll('[data-icon]')) {
  if (el.closest('nav')) el.setAttribute('aria-label',el.textContent);
  el.prepend(icon(el.dataset.icon));
}

const board = $('#board'), world = $('#world'), detail = $('#detail');
const narrow = matchMedia('(max-width:619px)'), overlay = matchMedia('(max-width:1050px)');
const collapsed = new Set(), tiles = new Map(), visible = new Set();
let view = 'home', highlight = null, panelRequest = 0, priorRows = '';
let scale = 1, offsetX = 0, offsetY = 0, bounds, autoFit = true;
const pressed = (el,value) => el.setAttribute('aria-pressed',String(value));
const pref = (name, value) => localStorage.setItem('surface.'+name, JSON.stringify(value));
const read = (name, fallback) => JSON.parse(localStorage.getItem('surface.'+name) ?? 'null') ?? fallback;
const pins = new Set(read('pins',[]));
const activeRow = () => current() || entries.find(r=>r.path===highlight?.path);
const subtitle = r => r.native ? r.native.platform+' · '+r.native.engine : r.sim ? r.screen.title+' · '+r.screen.device.name :
  r.ios ? 'iOS '+r.ios : 'Android '+r.android;

function showSide(side,on) {
  if (on && narrow.matches) document.body.classList.add(side==='left'?'no-right':'no-left');
  document.body.classList.toggle('no-'+side,!on);
  if (side==='right') {
    $('#inspector').hidden=!on;
    if (on) renderPanel().catch(alertUser);
  }
}
function adapt() {
  showSide('left',!narrow.matches);
  showSide('right',!narrow.matches);
}
narrow.onchange=overlay.onchange=adapt;
$('#sidebar').onclick=()=>showSide('left',document.body.classList.contains('no-left'));
$('#panel').onclick=()=>showSide('right',$('#inspector').hidden);
$('#mode-control').onclick=()=>{tab='design';showSide('right',true);};
function openLive(row) {
  view='home';
  if (overlay.matches) showSide('right',false);
  if (narrow.matches) showSide('left',false);
  pick(row.path);
}
function matching() {
  const q = $('#search').value.trim().toLowerCase(), kind = $('#kind').value;
  return entries.filter(r=>{
    const flags={all:true,sim:r.sim,phone:!r.sim,agents:r.agent,comments:r.open_notes,failed:r.failed};
    return flags[kind] && (view!=='simulators'||r.sim) &&
      [r.name,r.app,r.agent,r.last,subtitle(r)].join(' ').toLowerCase().includes(q);
  });
}
function sidebar(rows) {
  const left=$('#left');
  pressed($('#overview'),!selected&&!highlight&&view==='home');
  const signature=JSON.stringify([rows,selected,highlight?.path,[...pins],[...collapsed]]);
  if (signature===priorRows) return;
  priorRows=signature;
  const groups=new Map([['Agents',rows.filter(r=>r.agent)],['Featured',rows.filter(r=>pins.has(r.path))]]);
  for (const r of rows) {
    const name=r.sim?'App · '+r.app:'Phones';
    if (!groups.has(name)) groups.set(name,[]);
    groups.get(name).push(r);
  }
  const list=document.createDocumentFragment();
  for (const [name,items] of groups) {
    if (!items.length) continue;
    const head=button(name+'  '+items.length,()=>{
      if (!collapsed.delete(name)) collapsed.add(name);
      sidebar(rows);
    });
    head.className='group';
    head.append(icon('down'));
    head.setAttribute('aria-expanded',String(!collapsed.has(name)));
    list.append(head);
    if (collapsed.has(name)) continue;
    for (const row of items) {
      const agent=name==='Agents';
      const b=button('',()=>openLive(row));
      b.className='row';
      pressed(b,row.path===activeRow()?.path);
      const text=node('span','');
      text.append(node('b',agent?row.agent:row.name),node('small',agent?[row.name,row.last].filter(Boolean).join(' · '):subtitle(row)));
      const face=agent?node('span',String(row.agent).slice(0,2).toUpperCase()):icon('phone');
      if (agent) face.className='avatar';
      const dot=node('i','');
      dot.title=row.failed?'Last action failed':'Open';
      if (row.failed) dot.className='fail';
      b.append(face,text,dot);
      list.append(b);
    }
  }
  const scroll=left.scrollTop;
  left.replaceChildren(list);
  left.scrollTop=scroll;
}

function transform() {
  world.style.transform='translate('+offsetX+'px,'+offsetY+'px) scale('+scale+')';
  world.classList.toggle('compact',scale<.37||!$('#captions').checked);
  world.style.setProperty('--outline',2/scale+'px');
  $('#scale').textContent=Math.round(scale*100)+'%';
}
function fitAll() {
  if (!bounds||!board.clientWidth) return;
  autoFit=true;
  scale=Math.min(1,(board.clientWidth-48)/bounds.w,(board.clientHeight-94)/bounds.h);
  scale=Math.max(.01,scale);
  offsetX=(board.clientWidth-bounds.w*scale)/2;
  offsetY=(board.clientHeight-44-bounds.h*scale)/2;
  transform();
}
function zoom(factor,x=board.clientWidth/2,y=board.clientHeight/2) {
  autoFit=false;
  const next=Math.min(5,Math.max(.01,scale*factor));
  offsetX=x-(x-offsetX)*next/scale;
  offsetY=y-(y-offsetY)*next/scale;
  scale=next;
  transform();
}
new ResizeObserver(()=>{if(autoFit) fitAll();}).observe(board);
$('#minus').onclick=()=>zoom(.8);
$('#plus').onclick=()=>zoom(1.25);
$('#scale').onclick=()=>zoom(1/scale);
$('#all').onclick=fitAll;
board.onwheel=e=>{
  e.preventDefault();
  const rect=board.getBoundingClientRect();
  if (e.ctrlKey||e.metaKey||e.deltaMode||Math.abs(e.deltaY)>=60)
    zoom(Math.exp(-e.deltaY*(e.deltaMode ? .06 : .005)),e.clientX-rect.left,e.clientY-rect.top);
  else {autoFit=false;offsetX-=e.deltaX;offsetY-=e.deltaY;transform();}
};
let drag, moved=false;
board.onpointerdown=e=>{
  if (e.button!==0) return;
  moved=false;
  drag={x:e.clientX,y:e.clientY,a:offsetX,b:offsetY};
};
board.onpointermove=e=>{
  if (!drag) return;
  const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
  if (!moved&&Math.hypot(dx,dy)<4) return;
  moved=true;
  board.setPointerCapture(e.pointerId);
  board.classList.add('drag');
  autoFit=false;offsetX=drag.a+dx;offsetY=drag.b+dy;transform();
};
board.onpointerup=board.onpointercancel=()=>{drag=null;board.classList.remove('drag');};
board.onclick=e=>{
  if (!moved&&!e.target.closest('.frame')) selectTile(null);
};
board.onkeydown=e=>{
  if (e.key==='+'||e.key==='=') zoom(1.25);
  if (e.key==='-') zoom(.8);
  if (e.key==='0') fitAll();
};

let fetching=0;
const observer=new IntersectionObserver(changes=>{
  for (const change of changes) {
    const tile=tiles.get(change.target.dataset.key);
    if (!tile||tile.el!==change.target) continue;
    if (change.isIntersecting) visible.add(tile);
    else visible.delete(tile);
  }
  pump();
},{root:board});
function pump() {
  if (document.hidden||board.hidden||fetching>=4) return;
  for (const tile of visible) {
    if (tile.loading||tile.next>Date.now()) continue;
    if (!tile.sim&&!$('#previews').checked) continue;
    tile.loading=true;fetching++;
    preview(tile).catch(error=>{
      tile.caption.textContent='Preview unavailable';
      tile.el.title=error.message;
      tile.next=Date.now()+5000;
    }).finally(()=>{tile.loading=false;fetching--;pump();});
    if (fetching>=4) break;
  }
}
async function preview(tile) {
  if (tile.sim && !tile.package) {
    const scene=await request(tile.url);
    paint(scene,tile.canvas,Math.min(scene.width,300));
    tile.caption.textContent=(tile.live?'Live · ':'')+(scene.title||tile.title);
    tile.next=Infinity;
  } else {
    const bitmap=await createImageBitmap(await request(tile.image||tile.url));
    try {
      tile.canvas.width=300;
      tile.canvas.height=Math.round(300*bitmap.height/bitmap.width);
      tile.canvas.getContext('2d').drawImage(bitmap,0,0,300,tile.canvas.height);
      tile.caption.textContent=(tile.live?'Live · ':'Frame '+tile.id+' · ')+tile.title;
    } finally {bitmap.close();}
    tile.next=tile.live?Date.now()+1800:Infinity;
  }
}
setInterval(pump,800);
function selectTile(tile) {
  highlight=tile;
  tab='design';
  if (tile) showSide('right',true);
  else renderPanel().catch(alertUser);
  drawWorkspace();
}
function makeTile(row,id,live) {
  const key=row.path+'@'+id+(live?':live':'');
  if (tiles.has(key)) return tiles.get(key);
  const el=node('button',''), caption=node('span','Loading…'), thumb=document.createElement('canvas');
  const url=row.path+(row.sim?(row.frame_ids?'/frames/'+id:'/stamps'):'/screenshot.png');
  const tile={key,path:row.path,el,caption,canvas:thumb,live,sim:row.sim,url,id,title:subtitle(row),next:0};
  if (row.package) {
    tile.package=row.package;
    tile.image=live?row.path+'/screenshot.png':url+'.png';
    if (live) tile.url=row.path+'/stamps';
  }
  el.dataset.key=key;
  el.className=live?'frame live':'frame';
  el.setAttribute('aria-label',row.name+' · '+(live?'Live':'Frame '+id));
  el.append(thumb,caption);
  el.onclick=e=>{if (!moved||!e.detail) selectTile(tile);};
  el.ondblclick=()=>{if (live) openLive(row);};
  tiles.set(key,tile);
  observer.observe(el);
  return tile;
}
function place(el,x,y,w,h) {
  Object.assign(el.style,{left:x+'px',top:y+'px',width:w+'px',height:h+'px'});
  if (!el.isConnected) world.append(el);
}
function drawWorkspace() {
  const rows=matching();
  sidebar(rows);
  for (const b of document.querySelectorAll('[data-view]')) pressed(b,b.dataset.view===view);
  $('#builds').hidden=view!=='builds';
  board.hidden=!!selected||view==='builds';
  const used=new Set();
  for (const strip of world.querySelectorAll('.strip')) strip.remove();
  let y=0,w=0;
  for (const r of rows) {
    const ids=r.sim?r.frame_ids||[String(r.revision)]:['phone'];
    const shown=view==='simulators'?ids.slice(-1):view==='recordings'?ids.slice(0,-1):ids;
    if (!shown.length) continue;
    const device=r.sim?r.screen.device:r;
    const width=Math.round(480*device.width/device.height);
    const label=node('div','');
    label.className='strip';
    label.append(node('strong',r.name),node('small',shown.length+' frame'+(shown.length===1?'':'s')));
    place(label,0,y,Math.max(240,width*shown.length),30);
    y+=42;
    let x=0;
    for (const id of shown) {
      const tile=makeTile(r,id,id===ids.at(-1));
      if (x>0 && x+width>3300) {x=0;y+=544;}
      used.add(tile.key);
      place(tile.el,x,y,width,480);
      pressed(tile.el,tile===highlight);
      x+=width+30;
      w=Math.max(w,x-30);
    }
    y+=574;
  }
  for (const [key,tile] of tiles) {
    if (used.has(key)) continue;
    observer.unobserve(tile.el);visible.delete(tile);tile.el.remove();tiles.delete(key);
    if (tile===highlight) {
      highlight=null;
      renderPanel().catch(alertUser);
    }
  }
  bounds=used.size?{w,h:y-52}:null;
  $('#count').textContent=used.size;
  $('#zoom').hidden=board.hidden||!bounds;
  $('#empty').hidden=board.hidden||!!bounds;
  if (!bounds) {
    const filtered=$('#search').value||$('#kind').value!=='all';
    $('#empty h1').textContent=filtered?'No matching sessions':view==='recordings'?'No previous frames':'No sessions open';
    $('#empty p').textContent=filtered?'Change your search or filter.':view==='recordings'?
      'Use a simulator to capture screen changes.':'Connect a phone or start a simulator to see its screen here.';
    $('#create').hidden=!!filtered;
  }
  if (autoFit) fitAll();
}

function guarded(fn) {
  return async (...args)=>{try {await fn(...args);} catch(error) {alertUser(error);}};
}
// What is being typed for a device. The panel is drawn again whenever anything
// in the list changes, and must not take the text or the cursor away.
let typing={path:'',input:null};
function typingFor(path) {
  if (typing.path!==path||!typing.input) {
    typing={path,input:document.createElement('textarea')};
    typing.input.placeholder='Type on the device';
  }
  return typing.input;
}
async function renderPanel() {
  const serial=++panelRequest, row=activeRow(), tile=highlight;
  for (const b of document.querySelectorAll('[data-tab]')) pressed(b,b.dataset.tab===tab);
  if (!row||$('#inspector').hidden) {detail.replaceChildren();return;}
  const body=document.createDocumentFragment();
  const add=(text,fn)=>body.append(button(text,guarded(fn)));
  const control=(label,type)=>add(label,()=>action({type}));
  body.append(node('h2',row.name));
  if (tab==='notes') {
    const url=row.path+'/notes';
    const {notes}=await request(url);
    body.append(node('small','Session comments'));
    for (const n of notes) {
      body.append(node('p',n.text));
      add(n.done?'Reopen':'Resolve',async()=>{
        await request(url+'/'+n.id,{done:!n.done});await renderPanel();await refresh();
      });
    }
    const input=document.createElement('textarea');
    input.placeholder='Add a comment';
    input.setAttribute('aria-label',input.placeholder);
    body.append(input);
    add('Post comment',async()=>{
      if (!input.value.trim()) return;
      await request(url,{text:input.value.trim()});await renderPanel();await refresh();
    });
  } else if (tab==='activity') {
    add('Back to design',()=>{tab='design';return renderPanel();});
    const data=await request(row.path+'/log');
    for (const line of data.lines||data.log.map(l=>l.action)) body.append(node('p',line));
  } else {
    if (tile) {
      const live=button('Open live screen',()=>openLive(row));
      live.className='main';body.append(live);
    } else {
      if (!row.sim) control('Home','home');
      control('Back','back');
      if (row.package) control('Reload','reload');
      if (!row.sim&&!row.ios) control('Recent apps','recents');
      if (row.sim) add('Close session',async()=>{
        await request(row.path,null,'DELETE');await refresh();
      });
      else {
        // Put in once all is ready, as moving it takes the focus away.
        const input=typingFor(row.path), place=node('span','');
        place.id='typing';
        body.append(place);
        add('Send text',()=>action({type:'type',text:input.value}));
      }
    }
    add('Activity',()=>{tab='activity';return renderPanel();});
    add(pins.has(row.path)?'Unfeature':'Feature',()=>{
      if (!pins.delete(row.path)) pins.add(row.path);
      pref('pins',[...pins]);drawWorkspace();return renderPanel();
    });
    const data=await request(row.sim?(tile?.url||row.path+'/stamps'):row.path+'/tree');
    if (row.native) {
      body.append(node('h3',row.native.platform+' · '+row.native.engine),node('p',[row.native.entry,row.native.active].filter(Boolean).join(' · ')));
    }
    if (row.native?.gpu?.renderer) {
      const gpu = row.native.gpu;
      body.append(node('h3',gpu.live?'Metal · '+gpu.frames+' frames':'Metal · Offscreen'),node('p',gpu.renderer),
        node('p',gpu.draws+' draws · '+gpu.readbacks+' readbacks · '+gpu.compute+' compute '+(gpu.compute===1?'batch':'batches')),
        node('p','Virtual display timing'));
    }
    if (row.package) {
      body.append(node('h3',row.package.engine+' · Offline'),node('p',row.package.id));
      if (data.unsupported?.length) body.append(node('p','Unavailable plugins · '+data.unsupported.join(', ')));
    }
    const w=data.width||row.width, h=data.height||row.height;
    body.append(node('h3',data.title||(row.native?row.screen.title:subtitle(row))),node('p',w+' × '+h+(tile&&!tile.live?' · Frame '+tile.id:' · Live')));
    let bitmap;
    const redraw=target=>{
      if (!bitmap) return paint(data,target);
      target.width=w;target.height=h;
      target.getContext('2d').drawImage(bitmap,0,0,w,h);
    };
    if (tile&&row.sim) {
      if (tile.image) {
        const file=await request(tile.image);
        const url=URL.createObjectURL(file);
        bitmap=new Image();bitmap.src=url;
        try {await bitmap.decode();} finally {URL.revokeObjectURL(url);}
      }
      const previewCanvas=document.createElement('canvas');
      previewCanvas.style.cssText='width:100%;max-height:30vh;object-fit:contain;border-radius:0';
      redraw(previewCanvas);
      body.append(previewCanvas);
    }
    const info=node('p','');
    body.append(node('h3','Layers'),info);
    for (const item of data.nodes||data.layers||[]) {
      if (!item.frame||item.visible===false) continue;
      const b=button(item.label||item.testID||item.role||'Layer',()=>{
        for (const other of detail.querySelectorAll('.layer')) pressed(other,b===other);
        const {x,y,w,h}=item.frame;
        info.textContent=[item.role,item.testID,w+' × '+h,'X '+x+'  Y '+y,item.color].filter(Boolean).join(' · ');
        const target=detail.querySelector('canvas');
        if (target) {
          redraw(target);
          const context=target.getContext('2d');
          context.strokeStyle='#286bf0';context.lineWidth=4;
          context.strokeRect(x,y,w,h);
        }
      });
      b.className='layer';
      body.append(b);
    }
  }
  if (serial!==panelRequest) return;
  const {input}=typing, had=input&&document.activeElement===input;
  body.querySelector('#typing')?.replaceWith(input);
  detail.replaceChildren(body);
  if (had&&input.isConnected) input.focus({preventScroll:true});
}
for (const b of document.querySelectorAll('[data-tab]')) b.onclick=guarded(()=>{
  tab=b.dataset.tab;return renderPanel();
});
function navigate(next) {
  view=next;
  autoFit=true;
  if (narrow.matches) showSide('left',false);
  if (selected && !narrow.matches) showSide('right',true);
  else if (narrow.matches) showSide('right',false);
  pick('');
}
for (const b of document.querySelectorAll('[data-view]')) b.onclick=guarded(async()=>{
  navigate(b.dataset.view);
  if (view==='builds') {
    const data=await request('apps');
    $('#live-gpu').closest('label').hidden=!data.runtime_tools;
    const [lab,health]=data.runtime_tools
      ? await Promise.all([request('compat-lab'),request('health')])
      : [{total:0},{state:'disabled'}];
    const indicator=$('#account-health');
    indicator.hidden=health.state==='disabled';
    indicator.textContent=health.state==='ready'
      ? 'Account health · '+health.flagged+' flagged · '+health.recent+' of '+health.total+
        ' scored in 24 hours · Mean '+(health.score??'unavailable')
      : 'Account health data unavailable';
    $('#lab').hidden=!lab.total;
    if(lab.total){
      $('#lab-summary').textContent='Compatibility lab · '+lab.total+' builds · '+new Date(lab.timestamp*1000).toLocaleString();
      $('#lab-stats').textContent=Object.entries(lab.summary).map(([k,v])=>v+' '+k).join(' · ');
      const kinds=Object.entries(lab.views?.launch_view||{});
      if(kinds.length){
        $('#lab-stats').textContent+=' · Launch details include '+kinds.map(([kind,n])=>n+' × '+kind).join(', ');
      }
      const changes=lab.comparison;
      $('#lab-change').hidden=!changes;
      $('#lab-delta').hidden=!changes?.changed_status.length;
      if(changes){
        const files=changes.changed_status;
        const reached=files.filter(r=>r.before==='launch-error' && changes.new_screens.includes(r.file));
        const visual=files.filter(r=>r.before==='empty' && changes.new_screens.includes(r.file));
        $('#lab-change').textContent='Same package hashes · '+reached.length+' launch failures now show a screen · '+
          visual.length+' previously empty now visible · '+changes.lost_screens.length+' screens lost';
        $('#lab-files').replaceChildren(...files.map(r=>node('li',r.file+' · '+r.before+' → '+r.after)));
      }
      $('#lab-blockers').replaceChildren(...lab.blockers.slice(0,8).map(([reason,n])=>node('li',n+' × '+reason)));
      const link=$('#lab-download');
      if(link.href) URL.revokeObjectURL(link.href);
      link.href=URL.createObjectURL(new Blob([JSON.stringify(lab,null,2)],{type:'application/json'}));
    }
    $('#release-list').hidden=!data.releases?.length;
    $('#releases').replaceChildren(...(data.releases||[]).map(release=>{
      const launch=button(release.name,guarded(async()=>{
        const session=await request('releases/'+release.id+($('#live-gpu').checked && ['gpu','system'].includes(release.id)?'/live':''),{});
        await refresh();
        openLive(entries.find(row=>row.id===session.id));
      }));
      launch.append(node('small',release.file.endsWith('.ipa')?'iOS · ARM64':'Android · DEX'));
      return launch;
    }));
    $('#examples').replaceChildren(...data.apps.map(app=>button('Open '+app,guarded(()=>create({app})))));
  }
});
$('#settings').onclick=()=>$('#prefs').showModal();
$('#filter').onclick=()=>$('#filters').showModal();
$('#filters').onclose=()=>{
  $('#filter').classList.toggle('active',$('#kind').value!=='all');
  navigate('home');
};
$('#search').oninput=()=>{
  if (selected||view==='builds'||highlight) pick('');
  if (view==='builds') view='home';
  autoFit=true;drawWorkspace();
};
for (const name of ['previews','captions']) {
  const input=$('#'+name);
  input.checked=read(name,true);
  input.onchange=()=>{pref(name,input.checked);transform();pump();};
}
$('#overview').onclick=()=>{
  $('#kind').value='all';$('#filter').classList.remove('active');
  $('#search').value='';navigate('home');
};
$('#return').onclick=()=>navigate('home');
document.addEventListener('keydown',e=>{
  if (e.key==='Escape'&&!document.querySelector('dialog[open]')&&e.target!==canvas) navigate('home');
});
async function create(options,example=false) {
  const {session}=await request('chats',options);
  if ($('#make').open) $('#make').close();
  if (example) {
    const {report}=await request('chats/'+session.id+'/subagents',{task:'ticket'});
    if (!report.ok) throw Error(report.detail);
  }
  $('#search').value='';$('#kind').value='all';$('#filter').classList.remove('active');
  await refresh();
  if (example) navigate('home');
  else openLive(entries.find(r=>r.id===session.id));
}
$('#compare').onclick=guarded(async e=>{
  const trigger=e.currentTarget;
  trigger.disabled=true;
  try {
    for (const device of ['phone','small','tablet']) {
      const session=await request('sessions',{device,app:'condo',name:'CondoDesk · '+device});
      const result=await request('sessions/'+session.id+'/example',{task:'ticket'});
      if (!result.ok) throw Error(result.detail);
    }
    await refresh();
    $('#overview').click();
  } finally {trigger.disabled=false;}
});
$('#native-only').onchange=e=>{$('#entry-select').hidden=!e.target.checked;};
$('#binary').onchange=guarded(async e=>{
  const file=e.target.files[0];if(!file) return;
  e.target.value='';
  if (file.size>128*1024*1024) throw Error('Package exceeds 128 MiB');
  const status=$('#launch-status');
  status.textContent='Opening '+file.name+'…';
  $('#binary').disabled=true;
  try {
    const controller=/\.(ipa|macho)$/i.test(file.name)?$('#controller').value.trim():'';
    const route='builds/native'+($('#live-gpu').checked?'-live':'')+(controller?'/'+encodeURIComponent(controller):'');
    const session=await request(($('#native-only').checked||$('#live-gpu').checked)?route:'builds',file);
    await refresh();
    status.textContent='';
    openLive(entries.find(r=>r.id===session.id));
  } catch(error) {
    status.textContent=error.message;
  } finally {$('#binary').disabled=false;}
});
$('#import').onchange=guarded(async e=>{
  const file=e.target.files[0];if(!file) return;
  e.target.value='';
  if (file.size>1024*1024) throw Error('Specification exceeds 1 MB');
  const spec=JSON.parse(await file.text());
  if (!spec.screens?.[spec.entry]?.body) throw Error('Select a Surface app specification');
  await create({app:file.name,spec});
});
$('#new').onclick=$('#create').onclick=()=>$('#make').showModal();
$('#cancel').onclick=()=>$('#make').close();
$('#make form').onsubmit=guarded(async e=>{
  e.preventDefault();
  await create({app:'condo',name:$('#label').value.trim(),device:$('#profile').value},$('#make-example').checked);
  e.target.reset();
});
adapt();
poll();
frames();

// A full guest is a shared device. Launching an interpreted build never starts it.
function renderIPhone(info) {
  $('#ios-host').hidden=!info;
  if (!info) return;
  const states = {
    missing:'No saved iPhone', incomplete:'Installation incomplete', install:'Installing iOS',
    restore:'Restoring iOS', patch:'Preparing guest', cloud:'Preparing guest',
    'no-host':'VM host unavailable', offline:'Start iPhone', starting:'Starting iPhone…',
    connecting:'Waiting for guest…', online:'Open iPhone'
  };
  const start=$('#ios-start');
  start.textContent=states[info.state]||'Unavailable';
  start.disabled=!['offline','online'].includes(info.state);
  const identity=[info.name,info.version && 'iOS '+info.version,
    info.memory_mb && info.memory_mb+' MB RAM'].filter(Boolean).join(' · ');
  $('#ios-summary').textContent=identity+'. '+(info.problem ||
    'One shared device. Local native releases run separately without starting this VM.');
}
$('#ios-start').onclick=guarded(async()=>{
  const existing=entries.find(r=>r.platform==='ios'&&!r.sim);
  if (existing) return openLive(existing);
  $('#ios-start').disabled=true;
  const info=await request('ios/start',{});
  renderIPhone(info);
  await refresh();
});
