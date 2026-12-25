'use strict';

const $ = (query, root = document) => root.querySelector(query);
const $$ = (query, root = document) => [...root.querySelectorAll(query)];
const icon = (id, cls = '') => `<svg class="${cls}" aria-hidden="true"><use href="#${id}"/></svg>`;
const apps = {
  fold:   ['STAR/Fold', 'folder', 'File manager', 'APP'],
  port:   ['STAR/Port', 'code', 'Code editor', 'DEV'],
  battle: ['Battle.net', 'game', 'Game launcher', 'GAME']
};
const designs = [
  ['Ghost tab', 'A dithered tab takes its place in the dock while the app starts.',
    'The tab stays on the launch display and turns into a normal window tab when the app opens. A failed launch leaves a small retry prompt above it.'],
  ['Orbit', 'A tiny ring carries the app icon beside the pointer.',
    'Move the pointer around the desktop. The ring follows just behind the tip, leaving the click target clear. An error stays put so you can reach Retry.'],
  ['Ribbon', 'Three folds carry the launch across the top panel.',
    'The panel temporarily shows the app beside the workspace number. The current window keeps keyboard focus. A slow start or error opens a short note below the panel.'],
  ['Viewfinder', 'Four corners mark where the new window will appear.',
    'A light outline previews the window while the desktop underneath stays usable. The corners settle into the real window frame when it arrives.'],
  ['Last row', 'The launcher folds down to just the row you picked.',
    'The selected row stays at the launcher position with a moving signal. It can turn into a retry prompt in place, without bringing the whole launcher back.'],
  ['Stopwatch', 'A small card under the clock shows real elapsed time.',
    'The clock shows how long you’ve waited. A slow app keeps counting, a confirmed failure offers Retry, and the card clears when the window appears.']
];
const states = {loading:['Launching',''],slow:['Slow start','watch'],failed:['Failed','alert'],opened:['Opened','check']};
const dialog = $('dialog');
const grid = $('.grid');
let app = 'fold', state = 'loading', selection = 0, savedOnly = false;
let saved = new Set(), playing = false, start = performance.now();
let timers = [], overrides = {}, jobs = new Map();
try {
  saved = new Set(JSON.parse(localStorage.getItem('wm-launch-saved') || '[]'));
  document.documentElement.classList.toggle('news',localStorage.getItem('wm-launch-theme') === 'news');
} catch {}
const number = i => String(i+1).padStart(2,'0');
const appIcon = () => icon(apps[app][1],'icon');
const stage = i => overrides[i] || state;
const item = i => `<article data-i="${i}">
  <div class="sample" data-do="expand" title="Open ${designs[i][0]} on the desktop"></div>
  <div class="caption">
    <button class="title" data-do="expand"><span>${number(i)}</span>${designs[i][0]}</button>
    <div class="tools">
      <button class="fav" data-do="save"></button>
      <button data-do="expand" title="Desktop preview" aria-label="Preview ${designs[i][0]}">${icon('expand')}</button>
    </div>
  </div>
  <p>${designs[i][1]}</p>
</article>`;
grid.innerHTML = designs.map((d,i) => item(i)).join('');
const cards = $$('article');
for (const group of $$('.controls')) {
  group.innerHTML = `<div role="group" aria-label="Application" class="seg apps">
    ${Object.entries(apps).map(([k,[label,glyph]])=>`<button data-app="${k}"><span style="color:var(--${k})">${icon(glyph)}</span>${label}</button>`).join('')}
  </div>
  <div role="group" aria-label="Launch state" class="seg states">
    ${Object.entries(states).map(([k,[label,glyph]])=>`<button data-state="${k}">${glyph?icon(glyph):'<i class="live"></i>'}${label}</button>`).join('')}
  </div>
  <button class="play" data-do="play"></button>`;
}
function preferences() {
  const news = document.documentElement.classList.contains('news');
  $('#theme').innerHTML = icon(news?'sun':'moon') + (news?'Newsprint':'Graphite');
  $('#theme').title = 'Switch to ' + (news?'Graphite':'Newsprint');
  $('#saved').innerHTML = icon('star') + 'Saved' + (saved.size?' ('+saved.size+')':'');
  $('#saved').setAttribute('aria-pressed',savedOnly);
  $('#saved').title = savedOnly ? 'Show all designs' : 'Show saved designs';
  function star(btn,i){
    btn.innerHTML = icon('star');
    btn.setAttribute('aria-pressed',saved.has(i));
    btn.title = (saved.has(i)?'Unsave ':'Save ') + designs[i][0];
    btn.setAttribute('aria-label',btn.title);
  }
  cards.forEach((card,i)=>{
    card.hidden = savedOnly && !saved.has(i);
    star($('.fav',card),i);
  });
  star($('#fav'),selection);
  $('#empty').hidden = !(savedOnly && !saved.size);
}
function controls() {
  for(const button of $$('[data-app]'))button.setAttribute('aria-pressed',button.dataset.app===app);
  for(const button of $$('[data-state]')){
    const actual=button.closest('dialog')?stage(selection):playing?stage(0):state;
    button.setAttribute('aria-pressed',button.dataset.state===(states[actual]?actual:state));
  }
  for(const btn of $$('.play')){
    const title = playing?'Stop demo':'Play launch';
    btn.innerHTML=icon(playing?'stop':'play')+'<span>'+title+'</span>';
    btn.title=playing?'Return to the selected state':state==='failed'?'Play a failed launch':state==='slow'?'Play a slow launch':'Play from the launcher to the open window';
    btn.setAttribute('aria-label',title);
  }
}
function wallpaper() {
  // The same 180 × 132 Drift tile as the desktop.
  const news = document.documentElement.classList.contains('news');
  let data='<svg xmlns="http://www.w3.org/2000/svg" width="180" height="132">';
  for(const [x,y] of [[0,0],[180,0],[90,66],[0,132],[180,132]]){
    const pts = Array.from({length:47},(_,n)=>(x+n-23)+','+(y+Math.round(5*Math.sin((n-23)*.135)))).join(' ');
    for(let j=-1;j<=1;j++)data+=`<polyline points="${pts}" transform="translate(0 ${j*6})" fill="none" stroke="${news?'#858781':'#373d43'}" stroke-width=".85"/>`;
  }
  document.documentElement.style.setProperty('--drift','url("data:image/svg+xml,'+encodeURIComponent(data+'</svg>')+'")');
}

const strips = '<span class="strips"><i></i><i></i><i></i></span>';
const meter = '<span class="meter"><b></b><b></b><b></b></span>';
const spectrum = '<span class="spectrum">'+Array.from({length:21},(_,i)=>`<i style="--lag:${-i*.108}s;--length:${26+72*Math.sin((i+1)*Math.PI/22)**1.15}%"></i>`).join('')+'</span>';
const cursor = `<svg class="pointer" viewBox="0 0 16 21" shape-rendering="crispEdges" aria-hidden="true">
  <path fill="#101217" stroke="#f8fbfc" stroke-linejoin="miter" stroke-width="1.4" d="M2 1v16l4-4 3 7 3-1.5-3-6.4h5Z"/>
</svg>`;
function actions(s) {
  const fail=s==='failed';
  return `<span class="buttons">${fail?`<button data-do="retry" title="Simulate a successful retry">${icon('retry')}Retry</button>`:''}<button data-do="dismiss" title="Dismiss indicator" aria-label="Dismiss indicator">${icon('close')}</button></span>`;
}
function note(s) {
  return `<div class="repair">${icon(s==='failed'?'alert':'watch')}${s==='failed'?'Couldn’t start':'No window yet'}${actions(s)}</div>`;
}
function readout(s) {
  return `<span class="loading-copy">${s==='loading'?'Starting…':s==='failed'?'Launch failed':'Still waiting'}</span>`;
}
function signal(i,s) {
  if(!['loading','slow','failed'].includes(s))return '';
  const fail=s==='failed', late=s==='slow', name=apps[app][0];
  const face=`${appIcon()}${name}`;
  const timer='<span class="time"></span>';
  switch(i){
    case 0:
      return `<div class="pending"><i class="pulse"></i>${fail?icon('alert')+name:face}<b class="runner"></b>${fail||late?note(s):''}</div>`;
    case 1:
      return fail?`<div class="issue">${icon('alert')}<div class="summary">${name}${readout(s)}</div>${actions(s)}</div>`:
        `<div class="cursor">${cursor}<span class="orbit">${appIcon()}</span><div class="mini">${name}${late?readout(s):''}</div></div>`;
    case 2:
      return `<div class="handoff">${strips}<span class="task">${fail?icon('alert')+name:face}</span>${readout(s)}
        <b class="tape"></b>${late||fail?note(s):''}</div>`;
    case 3:
      return `<div class="finder"><i></i><i></i><i></i><i></i><div class="target">
        ${fail?'':appIcon()}<div class="summary">${fail?icon('alert'):''}${name}</div>
        ${readout(s)}${fail||late?actions(s):''}</div></div>`;
    case 4:
      return `<div class="launch-row"><span class="run">${fail?'ERR':'RUN'}</span>
        <div class="summary">${name}${readout(s)}</div>${fail?actions(s):spectrum}${late?actions(s):''}</div>`;
    case 5:
      return `<div class="receipt"><span class="face">${fail?icon('alert'):appIcon()+'<i class="hand"></i>'}</span>
        <div class="readout"><strong>${name}</strong>${readout(s)}</div>${fail?actions(s):timer}${late?actions(s):''}</div>`;
  }
}
function launched() {
  const body=app==='port'?`<pre><em>const</em> workspace = <b>'Playtronics'</b>\n\n<em>function</em> openProject() {\n  return workspace\n}</pre>`:
    '<div class="list">'+(app==='fold'?['Home','Documents','Downloads','Music','Pictures','Projects']:['Game library','Favorites','Recently played','Installed','All games']).map((title,j)=>
    `<div>${j?appIcon():icon('next')}${title}<small>${j ? (app==='fold'?'Folder':'Collection'):''}</small></div>`).join('')+'</div>';
  return `<div class="arrival"><div class="cap">${appIcon()}${apps[app][0]}<span class="winctl">− □ ×</span></div>${body}</div>`;
}
function prompt() {
  const [name,,detail,tag]=apps[app];
  return `<div class="launcher">
    <div class="query"><span class="run">RUN</span>${name.toLowerCase()}<small>1 / 1</small></div>
    <div class="choice"><span class="run">${tag}</span><span>${name}</span><small>${detail}</small>${icon('return')}</div>
    <div class="hint">ENTER OPEN　 TAB NEXT　 ESC CLOSE</div>
  </div>`;
}
function draw(where,i,s) {
  const display=signal(i,s), open=s==='opened', title=apps[app][0];
  where.innerHTML=`<div class="scene v${i+1} ${s}" style="--app:var(--${app})" aria-label="${designs[i][0]} · ${title} · ${states[s]?.[0]||s}">
    <div class="wall"></div>
    <div class="shelf">
      <div class="cap">${icon('terminal')}STAR/Flux<span class="winctl">− □ ×</span></div>
      <pre><em>~/projects</em>  ›  ls\n\n  desktop      fonts      tools\n  docs         icons      themes\n\n<b>~/projects</b>  ›  ▏</pre>
    </div>
    <div class="topbar">
      ${icon('ribbon','logo')}<span class="workspace">01</span>
      ${i===2?display:''}
      <span class="now">${open?title:'STAR/Flux'}</span>
      <span class="camp">${icon('flame')} CAMPFIRE ${icon('next')}</span>
      <div class="tray">${icon('wifi')}${icon('sound')}${meter}<span class="clock"><span>FRI 25 DEC</span>11:28</span></div>
    </div>
    <div class="dock">
      <span class="pin">${icon('search')}${icon('terminal')}${icon('globe')}</span>
      <span class="${open?'tab':'active'}">${icon('terminal')}STAR/Flux</span>
      ${open?`<span class="active">${appIcon()}${title}</span>`:i===0?display:''}
    </div>
    ${i!==0 && i!==2 ? display : ''}
    ${s==='selecting'?prompt():open?launched():s==='dismissed'?`<div class="ready"><button data-do="reset">${icon('retry')}Show again</button></div>`:''}
  </div>`;
}
function render() {
  if(!dialog.open)controls();
  cards.forEach((card,i)=>draw($('.sample',card),i,stage(i)));
  if(dialog.open)renderDetail();
  updateTimer();
}
function renderDetail() {
  controls();
  $('#number').textContent=number(selection);
  $('#detail-name').textContent=designs[selection][0];
  const s=stage(selection);
  const detail=s==='failed'?'The app could not be started. Retry runs a successful launch in this preview.':
    s==='slow'?'No window has appeared yet. The app may still open.':designs[selection][2];
  $('#detail-description').textContent=detail;
  draw($('#desk'),selection,s);
  preferences();
  updateTimer();
}
function updateTimer(){
  const seconds=stage(5)==='slow'?12:0;
  const elapsed=Math.max(0,Math.floor((performance.now()-start)/1000));
  for(const node of $$('.time'))node.textContent=(seconds+elapsed)+'s';
}
setInterval(updateTimer,500);
function cancel(){
  timers.forEach(clearTimeout);timers=[];playing=false;
  for(const handle of jobs.values()) clearTimeout(handle);
  jobs.clear();overrides={};
}
function change(nextState=state){
  cancel();state=nextState;start=performance.now();render();
  $('#status').textContent=apps[app][0]+' · '+states[state][0];
}
function play(){
  if(playing){change();return}
  cancel();playing=true;
  const indices=dialog.open?[selection]:cards.map((_,i)=>i);
  const step=(s)=>{
    indices.forEach(i=>overrides[i]=s);
    start=performance.now();render();
    $('#status').textContent=s==='selecting'?'Selecting '+apps[app][0]:states[s][0];
  };
  const later=(time,callback)=>timers.push(setTimeout(callback,time));
  step('selecting');
  later(920,()=>step('loading'));
  if(state==='slow')later(3200,()=>step('slow'));
  later(state==='slow'?6700:state==='failed'?3150:3900,()=>{
    playing=false;
    const final=state==='failed'?'failed':'opened';
    if(!dialog.open) {state=final;overrides={};}
    else overrides[selection]=final;
    render();
    $('#status').textContent=states[final][0];
  });
}
function preview(i){
  cancel();selection=i;
  if(!dialog.open)dialog.showModal();
  $('#desk').focus({preventScroll:true});
  render();
}
function dismissDetail(){
  dialog.close();
  $('#desk').replaceChildren();
  change();
}
function next(n){
  const pool=cards.map((c,i)=>c.hidden?-1:i).filter(i=>i!==-1);
  if(pool.length)preview(pool[(pool.indexOf(selection)+n+pool.length)%pool.length]);
}
function save(i) {
  if(saved.has(i))saved.delete(i);else saved.add(i);
  try{localStorage.setItem('wm-launch-saved',JSON.stringify([...saved]))}catch{}
  preferences();
}
function localAction(i,action) {
  if(playing)cancel();
  clearTimeout(jobs.get(i));
  if(action==='reset') delete overrides[i];
  if(action==='dismiss') overrides[i]='dismissed';
  if(action==='retry'){
    overrides[i]='loading';
    if(i===5)start=performance.now();
    jobs.set(i,setTimeout(()=>{
      overrides[i]='opened';jobs.delete(i);
      draw($('.sample',cards[i]),i,'opened');
      if(dialog.open && selection===i)renderDetail();
    },2200));
  }
  render();
}
document.addEventListener('click',event=>{
  const t=event.target.closest('button,[data-do]');
  if(!t)return;
  const i=Number(t.closest('article')?.dataset.i??selection);
  if(t.dataset.app){app=t.dataset.app;change();return}
  if(t.dataset.state){change(t.dataset.state);return}
  switch(t.dataset.do||t.id){
    case 'theme':
      document.documentElement.classList.toggle('news');
      try{localStorage.setItem('wm-launch-theme',document.documentElement.classList.contains('news')?'news':'dark')}catch{}
      preferences();wallpaper();trails();break;
    case 'save':case 'fav':save(i);break;
    case 'saved':case 'all':savedOnly=!savedOnly;preferences();break;
    case 'expand':preview(i);break;
    case 'close':dismissDetail();break;
    case 'prev':next(-1);break;
    case 'next':next(1);break;
    case 'play':play();break;
    case 'dismiss':case 'retry':case 'reset':localAction(i,t.dataset.do);break;
  }
});
dialog.addEventListener('cancel',e=>{e.preventDefault();dismissDetail()});
dialog.addEventListener('click',e=>{
  const bounds=dialog.getBoundingClientRect();
  if(e.target===dialog && (e.clientX<bounds.left || e.clientX>bounds.right || e.clientY<bounds.top || e.clientY>bounds.bottom))dismissDetail();
});
document.addEventListener('keydown',event=>{
  if(event.altKey||event.metaKey||event.ctrlKey||event.repeat)return;
  if(/^[1-6]$/.test(event.key))preview(Number(event.key)-1);
  if(dialog.open&&event.key==='ArrowLeft')next(-1);
  if(dialog.open&&event.key==='ArrowRight')next(1);
  if(event.code==='Space'&&event.target.tagName!=='BUTTON'){event.preventDefault();play()}
});
$('#desk').addEventListener('pointermove',event=>{
  const cursor=$('#desk .cursor');
  if(!cursor)return;
  const r=$('#desk').getBoundingClientRect();
  const x=event.clientX-r.left, y=event.clientY-r.top;
  cursor.style.left=x+21+'px';cursor.style.top=y+25+'px';
  const flip=x>r.width-119, above=y>r.height-120;
  const orbit=$('.orbit',cursor),tag=$('.mini',cursor);
  orbit.style.left=flip?'-61px':'1px';
  orbit.style.top=above?'-72px':'0';
  tag.style.left=Math.max(-x-20+tag.offsetWidth/2+5,Math.min(r.width-x-25-tag.offsetWidth/2,flip?-49:12))+'px';
  tag.style.top=above?'-99px':'43px';
});

// A printed wake in the three ribbon inks, drawn on the device pixel grid.
function trails(){
  const canvas=$('#trails'), c=canvas.getContext('2d');
  const w=canvas.clientWidth,h=canvas.clientHeight;
  if(!w||!h)return;
  const s=devicePixelRatio||1;
  canvas.width=w*s;canvas.height=h*s;c.scale(s,s);
  const styles=getComputedStyle(document.documentElement);
  const inks=['--lagoon','--purple','--orange'].map(key=>styles.getPropertyValue(key));
  for(let j=0;j<3;j++){
    c.fillStyle=inks[j];
    for(let x=0;x<w;x+=4){
      const t=x/w;
      const center=h*(.61-.20*t+.16*Math.sin(t*7+j*1.23)-.13*Math.sin(t*3.4+j*.9));
      const span=(.28+.52*t+.21*Math.cos(t*8+j))*h*.38;
      for(let k=-10;k<=10;k++){
        const y=center+span*k/10;
        const strength=Math.sin(t*Math.PI*.95)**.85*(1-Math.abs(k)/11);
        if(y<7||y>h-8||strength<=.03)continue;
        c.globalAlpha=Math.min(1,.15*strength+strength**1.85);
        const a=(.5+strength*2.25);
        c.fillRect(x,Math.round(y),a,a);
      }
    }
  }
}
new ResizeObserver(trails).observe($('#trails'));
preferences();wallpaper();render();trails();
