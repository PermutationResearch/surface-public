// Inline icons share a 24 px grid. Sample controls are illustrations, never remote actions.
const paths={
 down:'M6 9l6 6 6-6',chevron:'M9 6l6 6-6 6',
 grid:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
 home:'M3 10l9-8 9 8v11h-6v-7H9v7H3z',
 file:'M3 6h18v15H3zM5 3h14M9 10h6',
 video:'M2 5h14v14H2zM16 10l6-4v12l-6-4',
 phone:'M7 2h10q2 0 2 2v16q0 2-2 2H7q-2 0-2-2V4q0-2 2-2M11 19h2',
 gear:'M12 2l9 5v10l-9 5-9-5V7z M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0',
 filter:'M3 4h18l-7 8v9l-4-3v-6z',
 left:'M2 4h20v16H2z M9 4v16',right:'M2 4h20v16H2z M15 4v16',
 search:'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0M15 15l6 6',
 plus:'M5 12h14M12 5v14',fit:'M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6',
 target:'M20 12a8 8 0 1 1-16 0 8 8 0 0 1 16 0M12 1v4m0 14v4M1 12h4m14 0h4M14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0',
 screen:'M2 4h20v13H2z M8 21h8M12 17v4',upload:'M12 16V3M7 8l5-5 5 5M3 15v6h18v-6',
 heart:'M12 21L3 12C-2 4 8 1 12 7 16 1 26 4 21 12z',
 chat:'M4 17a9 9 0 1 1 4 3l-6 2z',send:'M2 4l20-2-7 20-4-9zM11 13L22 2',
 save:'M5 3h14v18l-7-5-7 5z',user:'M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0M4 21a8 7 0 0 1 16 0',
 plays:'M3 4h18v16H3zM10 9v6l5-3z',signal:'M3 18v-3m4 3v-6m4 6V9m4 9V6m4 12V3',
 battery:'M2 7h18v10H2zM22 11v2M5 10h12v4H5z',
 Instagram:'M8 3h8q5 0 5 5v8q0 5-5 5H8q-5 0-5-5V8q0-5 5-5M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0M17 7h.2',
 TikTok:'M13 3h3q0 4 5 5v3q-3 0-5-2v7a6 6 0 1 1-7-6v3a3 3 0 1 0 4 3z',
 YouTube:'M5 5h14q3 0 3 7t-3 7H5q-3 0-3-7t3-7M10 9v6l5-3z',
 X:'M3 3h5l13 18h-5zM3 21l7.6-8.5M14 9l6-6'
}
export const icon=k=>'<svg viewBox="0 0 24 24" aria-hidden="true"><path d="'+paths[k]+'"/></svg>';
export const photos=['lake','cliffs','jungle','street','flower','building','coffee','dunes','window','field','fire-noodles','hot-chicken','buffalo-wings','birria-tacos','smash-burger','spicy-ramen'];
export const photo=k=>'/photos/'+k+'.jpg';
const titles=['Lake days','On the coast','Into the canopy','After hours','In full bloom','Lines & light','Morning ritual','Golden hour','Window light','Off the path','Extra heat','Hot chicken','Crispy wings','Taco night','Double stack','Ramen night'];
export function sample(platform,id){
 const name=titles[id], author=id<10?'field.notes':'table.notes', src=photo(photos[id]);
 const avatar='<img class="mini" src="'+src+'" alt="">';
 const image='<img class="media" src="'+src+'" alt="'+name+'">';
 const bar='<div class="system">9:41<b></b><span>'+icon('signal')+icon('battery')+'</span></div>';
 const foot='<div class="bottom">'+['home','search','plus','plays','user'].map(icon).join('')+'</div>';
 const actions='<div class="reactions">'+['heart','chat','send','save'].map(icon).join('')+'</div>';
 const by='<div class="by">'+avatar+author+'<span>•••</span></div>';
 if(platform==='Instagram')return bar+'<div class="mast">Instagram <span>'+icon('heart')+icon('send')+'</span></div><div class="stories">'+[0,2,4,5,7].map((x,i)=>'<span><img alt="" src="'+photo(photos[(id+x)%16])+'">'+['My story','studio','luna','wander','max'][i]+'</span>').join('')+'</div>'+by+image+actions+'<div class="copy"><strong>'+author+'</strong> '+name+'<p>View comments</p></div>'+foot;
 if(platform==='X')return bar+'<div class="mast">'+avatar+icon('X')+icon('gear')+'</div><div class="xtabs">For you　　　 Following</div>'+by+'<div class="copy">'+name+'</div>'+image+actions+by+'<div class="copy">A few favorites from this week.</div>'+foot;
 return image+bar+'<div class="over">'+(platform==='TikTok'?'Following　 For You':'Shorts')+icon('search')+'</div><div class="stack">'+avatar+['heart','chat','save','send'].map(icon).join('')+'</div><div class="caption"><strong>@'+author+'</strong><p>'+name+'</p>♫　Original audio</div>'+foot;
}
