import {icon,photo,photos,sample} from './art.mjs';
const $=id=>document.getElementById(id);
const stage=$('stage'),world=$('world');
const W=206,H=446,dx=262,dy=530;
const platforms=['Instagram','TikTok','YouTube','X'];
export const labels=['caption-studio','hook-finder','shorts-editor','post-review'];
export const tasks=['Caption','Hook','Shorts','Post'];
export const make=(tag,cls,text='')=>{
 const el=document.createElement(tag);el.className=cls;el.textContent=text;return el;
};
export function button(title,fn){
 const el=make('button','',title);el.onclick=fn;return el;
}
export function renderIcons(root){
 root.querySelectorAll('i[data-icon]').forEach(e=>e.innerHTML=icon(e.dataset.icon));
}
export function row(title,sub,fn,logo){
 const el=button('',fn);el.className='row';
 const text=make('span','rowText',title);text.append(make('em','',sub));
 el.append(logo,text);return el;
}
const platformIcon=p=>{
 const el=make('i','platform '+p);el.innerHTML=icon(p);return el;
}
function avatar(a){
 const el=make('span','avatar');
 el.innerHTML='<img alt="" src="'+photo(photos[(a.id*3+1)%16])+'">';
 el.append(platformIcon(a.platform));return el;
}
export function createAgent(id,platform,examples=false){
 const p=platforms.indexOf(platform),num=Math.floor(id/4);
 return {id,platform,p,name:labels[p]+(num?'-'+(id+1):''),mode:'original',brief:'',history:[],index:0,message:'',status:'',recent:[],
  live:{kind:'empty',name:'Connect source',frames:[]},files:[],samples:examples?photos.map((_,i)=>{
     const image=(i+p*5)%16;
     return {kind:'sample',image,name:photos[image].replaceAll('-',' '),frames:[]}
  }):[]};
}
export function initBoard(agents,selected,select,overview){
 renderIcons(document);
 let x=0,y=0,zoom=1,width,height,fit=false,drag,skipClick=false;
 const view={examples:true,filter:'all'};
 let cards=[];
 function transform(){
   world.style.transform='translate('+x+'px,'+y+'px) scale('+zoom+')';
   world.classList.toggle('tiny',zoom<0.43);
   $('scale').textContent=Math.round(zoom*100)+'%';
 }
 function zoomTo(level,cx=stage.clientWidth/2,cy=stage.clientHeight/2){
   fit=false;
   const next=Math.max(.025,Math.min(3,level));
   x=cx-(cx-x)*next/zoom;y=cy-(cy-y)*next/zoom;zoom=next;transform();
 }
 function fitAll(){
   fit=true;
   zoom=Math.min(1,(stage.clientWidth-64)/width,(stage.clientHeight-105)/height);
   x=(stage.clientWidth-width*zoom)/2;y=(stage.clientHeight-height*zoom)/2-12;
   transform();
 }
 function focus(a,exact=false){
   const c=a.active?.card;
   if(!c)return;
   fit=false;
   const w=stage.clientWidth,h=stage.clientHeight;
   const wide=w>620 && !exact && a.visible.length>1;
   zoom=wide?Math.min(w/(dx*3+124),h/805,1.15):Math.min(w/(W+75),h/(H+160),1.6);
   const mid=wide?a.start+(Math.min(3,a.visible.length)-1)*dx/2+W/2:c.offsetLeft+W/2;
   x=w/2-mid*zoom;
   y=wide?Math.max(46,Math.min(h*.115,96))-c.offsetTop*zoom:(h-H*zoom)/2-c.offsetTop*zoom-10;
   transform();
 }
 function jump(a,f,exact=false){
   if(!a.visible.includes(f)){view.filter='all';view.examples=true;a.active=f;layout();}
   select(a,f);focus(a,exact);
 }
 function addCard(a,f,i){
   const el=make('button','phone '+a.platform+' '+f.kind);
   el.dataset.agent=a.id;el.setAttribute('aria-label',a.platform+' · '+f.name);
   el.style.left=a.start+(i%3)*dx+'px';el.style.top=Math.floor(i/3)*dy+'px';
   const tag=make('span','tag',(i?a.platform+' '+(i+1):a.platform));
   tag.prepend(make('i','dot'));tag.append(make('span','kind',f.kind==='sample'?'Sample':f.kind==='live'?'Live':f.kind==='empty'?'':f.kind==='capture'?'Capture':'File'));
   const glass=make('span','glass');
   if(f.kind==='sample')glass.innerHTML=sample(a.platform,f.image);
   else if(f.kind==='live')glass.append(a.reader);
   else if(f.frames.length){
     const img=new Image();img.src=f.frames[0];img.alt=f.name;glass.append(img);
   }else{
     glass.innerHTML=icon('plus');glass.append(make('span','','Connect '+a.platform));
   }
   const cursor=make('span','cursor',a.name);
   el.append(tag,glass,cursor);
   el.onclick=()=>{const close=zoom<.5;select(a,f);if(close)focus(a);};
   el.ondblclick=()=>focus(a,true);
   f.card=el;cards.push({a,f,el});world.append(el);
 }
 function layout(){
   for(const {f} of cards)delete f.card;
   cards=[];world.replaceChildren();width=0;height=H;
   for(const a of agents){
     const frames=[...(a.stream?[a.live]:[]),...a.files,...(view.examples?a.samples:[])];
     a.visible=frames.filter(f=>view.filter==='all'||view.filter===f.kind);
     if(!a.visible.length)a.visible=[a.live.kind==='empty'?a.live:(a.blank??={name:'No matches',kind:'empty',frames:[]})];
     if(!a.visible.includes(a.active))a.active=a.visible[0];
     a.start=width?width+310:0;
     a.visible.forEach((f,i)=>addCard(a,f,i));
     width=a.start+(Math.min(3,a.visible.length)-1)*dx+W;
     height=Math.max(height,Math.floor((a.visible.length-1)/3)*dy+H);
   }
   $('total').textContent=cards.filter(c=>c.f.kind!=='empty').length;
   $('agentCount').textContent=agents.length;
   $('overview').title=$('total').textContent+' frames in view';
   sync();
   if(fit)fitAll();
 }
 function frameRow(a,f){
    const pic=f.kind==='sample'||f.frames.length?make('img','thumb'):platformIcon(a.platform);
    if(pic.tagName==='IMG'){pic.src=f.kind==='sample'?photo(photos[f.image]):f.frames[0];pic.alt='';}
    const r=row(f.name,f.kind==='empty'?'No source':f.kind,jump.bind(null,a,f),pic);
    r.classList.toggle('chosen',selected()===a&&a.active===f);return r;
 }
 function search(){
   const q=$('search').value.trim().toLowerCase();
   $('groups').hidden=!!q;$('results').hidden=!q;
   if(!q)return;
   const hits=cards.filter(({a,f})=>[a.name,a.platform,f.name].join(' ').toLowerCase().includes(q));
   $('results').replaceChildren(...hits.map(({a,f})=>frameRow(a,f)));
   if(!hits.length)$('results').textContent='No matches';
 }
 $('search').oninput=search;
 function sync(){
   const a=selected();
   $('overview').classList.toggle('chosen',!a);
   for(const item of agents){
     const status=item.status||(item.error?'Check source':item.watching?'Watching':item.stream?'Sharing':item.history.length?item.history.length+(item.history.length===1?' draft':' drafts'):item.files.length?'Ready':item.active?.kind==='sample'?'Sample preview':'No source');
     if(!item.button){
       const b=row(item.name,status,()=>jump(item,item.active),avatar(item));
       b.dataset.network=item.platform;b.append(make('i','presence'));item.button=b;$('agents').append(b);
     }
     item.button.querySelector('em').textContent=status;
     item.button.classList.toggle('busy',!!item.status);
     item.button.classList.toggle('active',!!item.stream);
     item.button.setAttribute('aria-pressed',a===item);
   }
   for(const {a:item,el,f} of cards){
     const active=item===a&&f===item.active;
     el.setAttribute('aria-pressed',active);
     el.classList.toggle('working',!!item.status&&item.job===f);
   }
   $('platforms').replaceChildren(...platforms.map((p,i)=>{
     const item=agents[i];
     const b=row(p,item.visible.filter(f=>f.kind!=='empty').length+' frames',()=>jump(item,item.active),platformIcon(p));
     b.innerHTML+=icon('chevron');b.classList.toggle('chosen',a===item);return b;
   }));
   const group=a||agents[0];$('groupName').textContent=group.platform;
   $('groupCount').textContent=group.visible.length;
   $('frames').replaceChildren(...group.visible.map(f=>frameRow(group,f)));
   search();
 }
 $('minus').onclick=()=>zoomTo(zoom/1.25);
 $('plus').onclick=()=>zoomTo(zoom*1.25);
 $('scale').onclick=()=>zoomTo(1);
 $('overview').onclick=$('fit').onclick=()=>{overview();sync();fitAll();};
 $('focus').onclick=$('locate').onclick=()=>{const a=selected()||agents[0];jump(a,a.active,true);};
 $('findAgent').onclick=()=>focus(selected());
 stage.addEventListener('wheel',e=>{
   e.preventDefault();
   const r=stage.getBoundingClientRect();
   if(e.shiftKey||Math.abs(e.deltaX)>Math.abs(e.deltaY)){fit=false;x-=e.deltaX||e.deltaY;transform();}
   else zoomTo(zoom*Math.exp(-Math.max(-200,Math.min(200,e.deltaY))*(e.ctrlKey?.008:.002)),e.clientX-r.left,e.clientY-r.top);
 },{passive:false});
 stage.onpointerdown=e=>{
   if(e.target.closest('.dock')||e.button>0)return;
   skipClick=false;drag={px:e.clientX,py:e.clientY,x,y};
 };
 stage.onpointermove=e=>{
   if(!drag)return;
   const dx=e.clientX-drag.px,dy=e.clientY-drag.py;
   if(!skipClick&&Math.hypot(dx,dy)<5)return;
   fit=false;skipClick=true;stage.setPointerCapture(e.pointerId);
   x=drag.x+dx;y=drag.y+dy;transform();
 };
 stage.onpointerup=stage.onpointercancel=()=>drag=null;
 stage.addEventListener('click',e=>{if(skipClick&&!e.target.closest('.dock')){e.stopPropagation();skipClick=false;}},true);
 stage.onkeydown=e=>{
   if(['+','=','-','0'].includes(e.key)){e.preventDefault();$(e.key==='0'?'fit':e.key==='-'?'minus':'plus').click();}
 };
 new ResizeObserver(()=>{if(fit)fitAll();else if(selected())focus(selected());}).observe(stage);
 layout();focus(agents[0]);
 return {layout,sync,focus,jump,fitAll,view,cards:()=>cards};
}
