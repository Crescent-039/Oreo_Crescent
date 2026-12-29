'use strict';
const $ = id => document.getElementById(id);
const each = (selector, callback, root=document) => root.querySelectorAll(selector).forEach(callback);
const label = (id,t) => {const v=t==null?'':String(t); if($(id).textContent!==v) $(id).textContent=v;};
const node = (tag,cls='',s='') => {const x=document.createElement(tag);x.className=cls;x.textContent=s;return x;};
const empty = s => node('div','empty',s);
const pad = (v,n=2) => String(v).padStart(n,'0');
function button(text,callback,cls='',tip=''){
  const b=node('button',cls,text);b.type='button';b.title=tip;b.onclick=callback;return b;
}
function setOptions(target,entries,chosen=null) {
  const sel=typeof target==='string'?$(target):target;
  const old=chosen??sel.value;
  const rows=entries.map(row=>Array.isArray(row)?row:[row,row]);
  const k=JSON.stringify(rows);
  if(sel.dataset.list!==k){
    sel.replaceChildren(...rows.map(([v,t])=>new Option(t,v)));
    sel.dataset.list=k;
  }
  if(rows.some(([v])=>String(v)===String(old))) sel.value=old;
}
const type={line:'对白',card:'标题',cue:'事件',choice:'抉择',await:'信号',set:'赋值',branch:'分支',pause:'停顿',end:'结束'};
const mode={Movie:'过场',Radio:'环境',Guide:'引导',Focus:'聚焦'};
const note={same:'已同步',start:'源文件',error:'需修复',restart:'需重开',logic:'规则变更',ui:'界面变更'};
const goalState=['隐藏','进行中','已完成','失败'];
const amount=(v=0)=>Math.floor(v/1000000);
const readable={parallelDone:'并行结束',relaySeen:'收到电台',route:'路线',saved:'医生获救',scriptResult:'脚本结果',timeoutTaken:'执行超时',chapterNo:'章节编号'};
let state={},meta={},ids={},pages=[],vars={},selected='',tab='director',oldSession=-1,oldKey='';
let busy=false,polling=false,offline=false,closed=false,lastMessage='',until=0,problem='';
let focusFile='',base='',savedText='',trying=0,follow=true,pollCount=0;
function report(message,isError=false) {
  lastMessage=message;until=Date.now()+(isError?14000:4900);
  if(isError)problem=message;
  announce();
}
function announce(){
  const err=problem||state.error||state.state?.faults?.join(' · ')||state.state?.feedback||'';
  const warn=state.change==='restart'?'本局保留原版。改动需要重新开局，可选场景预设作为入口。':'';
  $('banner').hidden=!(err||warn);
  $('locate').hidden=!err;
  label('issue',err||warn);
  const latest=state.log?.[0];
  label('notice',busy?'正在处理…':Date.now()<until?lastMessage:latest?.text||state.root||'');
  $('notice').title=$('notice').textContent;
  $('notice').className=err?'error':'';
}
async function api(action,params={}){
  const res=await fetch('call',{method:'POST',headers:{'Content-Type':'application/json','X-Story-Editor':'1'},
    cache:'no-store',body:JSON.stringify({...params,action})});
  let body;try{body=await res.json();}catch{throw Error('排练台未返回有效内容');}
  if(!res.ok||!body.ok)throw Error(body.error||'本地服务不可用，请重新打开排练台。');
  return body.result;
}
function begin(text){
  busy=true;problem='';clearTimeout(trying);trying=setTimeout(()=>{label('working',text+'…');$('working').hidden=false;},220);
}
function finish(){
  clearTimeout(trying);busy=false;$('working').hidden=true;
}
async function execute(action,args={},tip='执行中',callback){
  if(busy||closed) return;
  begin(tip);
  try{
    const value=await api(action,args);
    if(typeof value==='string') report(value);
    else if(value?.message)report(value.message);
    await pull(true);
    if(callback)await callback(value);
    return value;
  }catch(e){report(e.message,true);await pull(true);}
  finally{finish();announce();}
}
const send=(op,id,value)=>execute('send',{op,id,value},'发送排练指令');
async function pull(force=false){
  if((busy||polling)&&!force||closed)return;
  const which=++pollCount;
  polling=true;
  try{
    const result=await api('status',{version:state.version});
    if(which!==pollCount)return;
    const old=(state.meta?.stage||'')+'|'+(state.project||'');
    const changed=Boolean(result.meta);
    state={...state,...result};offline=false;
    meta=state.meta||{};ids=meta.ids||{};pages=meta.pages||[];vars=state.state?.vars||{};
    const key=(meta.stage||'')+'|'+state.project;
    if(changed){
      if(old!==key){selected='';follow=true;$('query').value='';oldKey='';}
      setup();fileList();pickers();watches();missionRows();
    }
    if(oldSession!==state.session){oldSession=state.session;follow=true;}
    refresh(changed);
    refreshCampaign(changed);
  }catch(e){
    if(which!==pollCount||closed)return;
    offline=true;label('status','连接中断');$('status').className='badge error';
    label('notice','无法连接本机排练台，请检查启动窗口。'+e.message);
    if(!(e instanceof TypeError))console.error(e);
  }finally{if(which===pollCount)polling=false;}
}
function setup(){
  const m=meta;
  setOptions('project',(state.projects||[]).map(id=>[id,id===state.project?(m.title?m.title+' · ':'')+id:id]),state.project);
  setOptions('stage',(m.stages||[]).map(([v,t],i)=>[v,pad(i+1)+'  '+t]),m.stage);
  setOptions('difficulty',m.difficulties||[],m.difficulty);
  setOptions('preset',[['','从本关开场'],...Object.entries(m.presets||{})]);
  setOptions('bpFlag',ids.flags||[]);
  $('watch').checked=state.auto;
  ['project','difficulty','stage'].forEach(id=>$(id).disabled=state.live);
  $('project').title=state.root||'';
  $('create').disabled=state.live;
  if(!pages.find(x=>x.id===selected))selected=pages[0]?.id||'';
  document.title=(m.title?m.title+' · ':'')+'Oreo 排练台';
}
function millis(ms){
  return pad(Math.floor(ms/60000))+':'+pad(Math.floor(ms/1000)%60)+'.'+pad(Math.floor(ms/10)%100);
}
function refresh(changed){
  const s=state.state||{}, live=state.live, paused=s.paused, phase=vars['ice.beacon:phase'];
  const current=pages[(vars['story.lab:node']||0)-1];
  const bp=s.breakpoint||'';
  const now=[state.session,vars['story.lab:ticket'],current?.id,s.paused,bp,JSON.stringify(state.points)].join('/');
  const movement=oldKey!==now;
  oldKey=now;
  if(movement&&follow&&current)selected=current.id;
  const running=!live?'待启动':paused?bp?'断点暂停':'已暂停':'排练中';
  $('status').className='badge '+(!live?'':paused?'paused':'live');
  label('status',running);
  label('playing',live?running+(bp?' · '+friendlyBreak(bp):''):'未连接游戏');
  $('playing').className='dot '+(!live?'hint':paused?'paused':'good');
  $('playing').title=bp;
  $('start').querySelector('span').textContent=live?'重新开局':'从源文件启动';
  label('frame','F '+pad(s.frame||0,6));
  label('clock',millis((s.frame||0)*(meta.frameMs||32)));
  $('pause').querySelector('span').textContent=paused?'继续':'暂停';
  $('pause').querySelector('use').setAttribute('href',paused?'#i-play':'#i-pause');
  each('[data-live]',el=>el.disabled=!live);
  $('again').disabled=!live||!['line','choice','card'].includes(current?.kind);
  $('next').disabled=!live||!current||current.kind==='choice';
  $('jump').disabled=!selected;
  $('toggleBreak').disabled=!selected;
  $('editNode').disabled=!selected;
  $('step').disabled=!live;
  if(changed||movement){renderNodes();renderBreaks();selectedInfo();if(movement&&follow&&current&&tab==='director')scrollToNode();}
  transcript(current);
  renderSlots();
  label('phase',phase?['','接通电台','护送车队','守卫北门','结算','胜利','失败'][phase]||'阶段 '+phase:'');
  renderGoals();
  updateFlags();
  if(tab==='battle')renderBattle();
  if(tab==='history')logs();
  const change=state.change||'start';
  label('sourceState',note[change]||'源文件');
  $('sourceState').className='dot '+(state.error?'error':change==='restart'?'warn':change==='same'?'good':'hint');
  label('stamp',live?'规则 '+s.rules+'  /  本机静音':'本机静音 · '+(meta.map||'源工程'));
  announce();
}
function friendlyBreak(text){
  const m=text.match(/^story\.radio:visit(\d+)/);
  if(m)return pages[Number(m[1])-1]?.id||text;
  const f=text.match(/^story\.lab:f(\d+) = (.*)/);
  if(f)return (ids.flags?.[+f[1]-1]||'变量')+' = '+f[2];
  return text.replace('frame','帧');
}
function transcript(active){
  const s=state.state||{},live=state.live,shot=s.shot;
  const p=live?active:pages.find(n=>n.id===selected);
  const visible=['line','card','choice'].includes(p?.kind);
  const title=p?.speaker||p?.title||type[p?.kind]||(live?'等待下一段演出':meta.title||'未选择工程');
  const text=live?(s.text||{}):{};
  let words=[text['story.radio:line1'],text['story.radio:line2'],text['story.radio:line3']].filter(Boolean).join('');
  if(!words||!visible)words=p?.label||(!live?'选择关卡后，从源文件直接开局。':'当前没有通话。可从左侧选择节点试播，或在战场页触发剧情。');
  label('channel',!live?'剧本预览':shot?mode[shot.mode]||shot.mode:'实时通讯');
  label('chapter',p?.role||meta.stages?.find(x=>x[0]===meta.stage)?.[1]||'');
  label('speaker',title);label('words',words);
  const face=p?.portrait?'art/'+p.portrait:'';
  if($('face').dataset.photo!==face){
    $('face').dataset.photo=face;if(face)$('face').src=face;
    else $('face').removeAttribute('src');
  }
  $('face').hidden=!face;$('monitor').classList.toggle('faced',!!face);
  const start=vars['story.radio:started']||0,end=vars['story.lab:untilFrame']||0;
  const pc=live&&end>start?Math.min(100,Math.max(0,100*(s.frame-start)/(end-start))):0;
  $('progress').style.width=pc+'%';
  const key=String(live)+JSON.stringify(p?.choices||[]);
  if($('choices').dataset.key!==key){
    $('choices').dataset.key=key;
    $('choices').replaceChildren(...(p?.choices||[]).map((t,i)=>{
      const b=button((i+1)+'  '+t,()=>send('choice',null,i+1));b.disabled=!live;return b;
    }));
  }
}
function isArmed(id){return (state.points||[]).some(b=>b.kind==='node'&&b.id===id);}
function scrollToNode(){
  const list=$('nodes'),line=list.querySelector('.node.chosen');
  if(line){
    const delta=line.getBoundingClientRect().top-list.getBoundingClientRect().top;
    if(delta<0||delta+line.offsetHeight>list.clientHeight)list.scrollTop+=delta-list.clientHeight*.36;
  }
}
function renderNodes(){
  const list=$('nodes'),query=$('query').value.trim().toLowerCase(),scroll=list.scrollTop;
  const found=[];
  pages.forEach((p,i)=>{
    if(query&&![p.id,p.label,p.speaker,type[p.kind],p.choices.join(' ')].join(' ').toLowerCase().includes(query))return;
    const active=vars['story.lab:node']===i+1,armed=isArmed(p.id);
    const box=node('div','node'+(selected===p.id?' chosen':'')+(active?' active':''));
    box.dataset.id=p.id;
    const pin=button('',()=>togglePin(p.id),'pin'+(armed?' armed':''),armed?'移除断点':'设置断点');
    pin.setAttribute('aria-label',pin.title+' '+p.id);pin.setAttribute('aria-pressed',String(armed));
    const go=button('',()=>{follow=false;selected=p.id;renderNodes();selectedInfo();if(!state.live)transcript();},'choose');
    const row=node('div','row');
    row.append(node('b','',pad(i+1)),node('span','kind t-'+p.kind,type[p.kind]||p.kind),node('span','title',p.speaker||p.id));
    if(active)row.append(node('span','here','当前'));
    go.append(row,node('small','',p.label));go.title=p.id+' · '+p.label;
    box.append(pin,go);found.push(box);
  });
  list.replaceChildren(...(found.length?found:[empty('没有匹配的节点')]));
  list.scrollTop=scroll; label('count',query?found.length+' / '+pages.length:pages.length);
}
function selectedInfo(){
  const p=pages.find(n=>n.id===selected);
  label('selectedID',p?.id||'—');$('selectedID').title=p?.id||'';
  label('selectedInfo',p?(type[p.kind]||p.kind)+(p.frames?' · '+p.frames+' 帧':'')+(p.voice?' · 有配音':''):'');
  label('selectedText',p?((p.speaker?p.speaker+'　':'')+p.label+(p.choices?.length?'　'+p.choices.join(' / '):'')):'请选择节点');
  label('toggleBreak',isArmed(selected)?'移除断点':'设置断点');
}
function setPoints(points){return execute('break',{points},'更新断点');}
function togglePin(id) {
  const points=state.points||[];
  return setPoints(isArmed(id)?points.filter(x=>!(x.kind==='node'&&x.id===id)):[...points,{kind:'node',id}]);
}
function renderBreaks(){
  const items=state.points||[];
  label('nBreak',items.length);$('clear').disabled=!items.length;
  if(!items.length){$('breaks').replaceChildren(empty('尚未设置断点'));return;}
  $('breaks').replaceChildren(...items.map((p,i)=>{
    const t=p.kind==='node'?p.id:((p.kind==='frame'?'帧':p.id)+' = '+p.value);
    const hit=friendlyBreak(state.state?.breakpoint||'')===t;
    const row=node('div','row'+(hit?' hit':''));
    row.append(node('span','',t),button('×',()=>setPoints(items.filter((_,n)=>n!==i)),'light end','移除断点 '+t));return row;
  }));
}
function renderSlots(){
  const rows=state.state?.slots||[],slot=Number($('slots').value||1);
  setOptions('slots',Array.from({length:8},(_,i)=>{
    const c=rows.find(x=>x.id===i+1);
    return [i+1,pad(i+1)+'  '+(c?('F '+c.frame+(c.usable?'':' · 失效')):'空')];
  }));
  $('restore').disabled=!state.live||!rows.some(x=>x.id===slot&&x.usable);
  label('nSave',rows.length?rows.length+' / 8':'仅本局');
}
function renderGoals(){
  const list=$('goals'),goals=ids.goals||[],visible=[];
  goals.forEach((id,i)=>{
    const v=vars['story.goals:row'+(i+1)]||0,n=amount(v);
    const tag=$('objStatus'+i);
    if(tag){
      tag.textContent=goalState[n]||'—';
      tag.className='tag '+['hint','warn','good','error'][n];
    }
    if(!n)return;
    const line=node('div','listrow '+(n===2?'done':n===3?'failed':''));
    const value=v%1000000;
    line.append(node('span','',meta.goalNames[i]),node('span','hint mono',id),node('span','end '+['hint','warn','good','error'][n],goalState[n]+(value&&n===1?' · '+value:'')));
    visible.push(line);
  });
  list.replaceChildren(...(visible.length?visible:[empty(state.live?'等待目标下达':'本关已配置 '+goals.length+' 个目标，开局后显示进度。')]));
}
function watches(){
  const entries=(ids.flags||[]).map((name,i)=>{
    const line=node('div','listrow'),left=node('label','',readable[name]||name);
    left.title=name;left.htmlFor='v'+i;
    const actual=node('span','mono number');actual.id='num'+i;
    const edit=node('input');edit.type='number';edit.id='v'+i;edit.min=-2147483647;edit.max=2147483647;edit.setAttribute('aria-label','变量 '+name);
    const commit=async()=>{
      if(!edit.value||!edit.checkValidity())return report('请输入整数',true);
      const result=await send('flag',name,Number(edit.value));
      if(result) {edit.dataset.dirty='';updateFlags();}
    };
    edit.oninput=()=>edit.dataset.dirty='1';
    edit.onkeydown=e=>{if(e.key==='Enter')commit();if(e.key==='Escape'){edit.dataset.dirty='';edit.blur();updateFlags();}};
    const b=button('写入',commit,'','提交变量 '+name);b.dataset.live='';
    line.append(left,actual,edit,b);
    return line;
  });
  $('watches').replaceChildren(...(entries.length?entries:[empty('可在 chapter.json 的 variables 中添加变量')]));
}
function updateFlags(){
  (ids.flags||[]).forEach((name,i)=>{
    const n=vars['story.lab:f'+(i+1)]??0,edit=$('v'+i);
    label('num'+i,state.live?n:'—');
    edit.disabled=!state.live;
    if(!edit.dataset.dirty&&document.activeElement!==edit)edit.value=n;
  });
}
function pickers(){
  $('actionPicker').replaceChildren();$('scenePicker').replaceChildren();
  const choices=[
    ['scripts','Lua 段落',['run','执行']],['clips','镜头环境',['clip','试镜']],
    ['events','事件',['event','触发']],['signals','信号',['signal','发送']],
    ['tracks','动作组',['track','执行'],['cancelTrack','取消']],
    ['marks','标记',['mark','显示'],['unmark','隐藏']],['bubbles','气泡',['bubble','播放']]
  ];
  choices.forEach(([channel,title,...buttons],i)=>{
    const list=channel==='marks'?meta.manualMarks||[]:ids[channel]||[];
    const row=node('div','row'),sel=node('select');
    sel.id='pick'+channel;sel.setAttribute('aria-label',title);setOptions(sel,list.length?list:['未设置']);
    const titleEl=node('label','',title);titleEl.htmlFor=sel.id;row.append(titleEl,sel);
    for(const [op,t] of buttons){
      const b=button(t,()=>send(op,sel.value));
      if(list.length)b.dataset.live='';else b.disabled=true;
      row.append(b);
    }
    $(i<2?'scenePicker':'actionPicker').append(row);
  });
}
function renderBattle(){
  const rows=(ids.actors||[]).map((id,i)=>{
    const hp=vars['story.lab:hp'+(i+1)],x=vars['story.lab:x'+(i+1)],y=vars['story.lab:y'+(i+1)];
    const row=node('div','listrow');
    row.append(node('span','mono grow',id),node('span','hint mono',x>=0&&y>=0?x+', '+y:'—'),node('span','number',hp||'—'));return row;
  });
  $('actors').replaceChildren(...(rows.length?rows:[empty('尚无演员')]));
  label('taskInfo','并行中 '+(vars['ice.beacon:tasks']||0));
  const s=state.state||{};
  label('battleInfo','已触发 '+(vars['story.lab:events']||0)+' · 待执行 '+(vars['story.lab:pending']||0)+' · 标绘 '+(s.layers?.length||0)+' · 气泡和标记 '+(s.labels?.length||0));
  label('movieNotice',s.shot?.mode==='Movie'?'当前过场独占镜头，先停播再试镜。':s.shot?('当前镜头 · '+mode[s.shot.mode]+'　'+s.shot.elapsed+' / '+s.shot.frames+' 帧'):'没有活动镜头。停播会结束当前通话。');
}
function missionRows(){
  $('objectives').replaceChildren(...(ids.goals||[]).map((name,i)=>{
    const item=node('div','listrow'),head=node('div','row'),status=node('span','tag');
    status.id='objStatus'+i;
    head.append(node('b','',meta.goalNames[i]),node('span','mono hint',name),status);
    const row=node('div','row');
    for(const [op,t] of [['restart','开始'],['done','完成'],['fail','失败'],['hide','隐藏']]){
      const b=button(t,()=>send(op,name));b.dataset.live='';row.append(b);
    }
    item.append(head,row);return item;
  }));
}
function logs(){
  const s=state.state||{};
  const rows=(state.log||[]).map(r=>{
    const a=node('div','listrow');
    a.append(node('time','',r.when),node('span',r.kind,r.text));return a;
  });
  $('logs').replaceChildren(...rows);
  const q=$('filter').value.toLowerCase();
  const fields=Object.entries(vars).filter(([k])=>k.toLowerCase().includes(q)).map(([k,v])=>{
    const row=node('div','listrow'),add=button('+',()=>setPoints([...(state.points||[]),{kind:'field',id:k,value:v}]),'light','按此值设置断点');
    row.append(node('span','allName grow',k),node('code','',v),add);return row;
  });
  $('all').replaceChildren(...(fields.length?fields:[empty('无可显示字段')]));
  const trace=(s.trace||[]).map(t=>node('div','listrow mono',t));
  $('trace').replaceChildren(...(trace.length?trace:[empty('等待脚本追踪')]));
}
const dirty=()=>!!focusFile&&$('source').value!==savedText;
function confirmDraft(){
  return !dirty()||confirm('当前草稿尚未保存，放弃这次修改？');
}
function fileList(){
  const el=$('files'),files=[...(state.files||[])];
  const mission='Missions/'+meta.stage;
  const rank=p=>p.startsWith(mission+'/')?0:p.startsWith('Shared/')?1:p.includes('/')?3:2;
  files.sort((a,b)=>rank(a)-rank(b)||a.localeCompare(b,'en'));
  let folder='';
  const all=[];
  for(const f of files){
    const i=f.lastIndexOf('/'),dir=i<0?'战役配置':f.slice(0,i);
    if(dir!==folder)all.push(node('h4','',folder=dir));
    const b=button(f.slice(i+1),()=>loadFile(f),f===focusFile?'chosen':'',f);
    b.dataset.path=f;all.push(b);
  }
  el.replaceChildren(...all);
}
function showPosition(){
  const t=$('source'),left=t.value.slice(0,t.selectionStart);
  label('cursor','行 '+(left.split('\n').length)+' · 列 '+(left.length-left.lastIndexOf('\n')));
}
function sourceChanged(){
  const lines=$('source').value.split('\n').length;
  if($('lines').dataset.lines!==String(lines)){
    $('lines').dataset.lines=String(lines);
    $('lines').textContent=Array.from({length:lines},(_,i)=>String(i+1)).join('\n')+'\n ';
    $('lines').scrollTop=$('source').scrollTop;
  }
  label('unsaved',dirty()?'未保存':'');
  $('format').disabled=!focusFile.endsWith('.json');
  $('save').disabled=!dirty();
  showPosition();
}
function goLine(i,n=0){
  const t=$('source');
  t.focus();
  t.setSelectionRange(i,i+n);
  t.scrollTop=Math.max(0,(t.value.slice(0,i).split('\n').length-5)*23);
  showPosition();
}
async function loadFile(path,needle='',line=0){
  if(!path||!confirmDraft())return;
  const data=await execute('load',{file:path},'读取文件');
  if(!data)return;
  focusFile=data.file;base=data.hash;savedText=data.text;
  label('filename',data.file);
  $('source').value=data.text;$('source').scrollTop=0;
  label('where',state.project+' / '+data.file+'　 UTF-8');
  sourceChanged();fileList();
  if(needle){
    const i=data.text.indexOf(JSON.stringify(needle));
    if(i>=0)goLine(i,needle.length+2);
  }else if(line>0)goLine(data.text.split('\n').slice(0,line-1).reduce((v,t)=>v+t.length+1,0));
}
async function save(){
  if(!dirty())return;
  const text=$('source').value;
  const result=await execute('save',{file:focusFile,base,text},'检查并保存源文件');
  if(result){base=result.hash;savedText=text;sourceChanged();}
}
function switchTab(name,autoLoad=true){
  tab=name;
  each('.page',el=>el.hidden=el.id!==name);
  each('[data-tab]',el=>el.classList.toggle('chosen',el.dataset.tab===name));
  if(name==='editor'&&autoLoad&&!focusFile){
    const path='Missions/'+meta.stage+'/mission.lua';
    loadFile((state.files||[]).includes(path)?path:state.files?.[0]);
  }
  if(name==='campaign'){refreshCampaign();loadCampaign();}
  if(name==='history')logs();
  if(name==='battle')renderBattle();
}
function start(entry=null){
  if(dirty()&&!confirm('草稿尚未保存。本次开局仅使用磁盘上的版本，继续吗？'))return;
  if(state.live&&!confirm('将结束当前排练并清除本局检查点。确定重新开局？'))return;
  const preset=$('preset').value;
  follow=true;
  execute('start',{stage:$('stage').value,difficulty:$('difficulty').value,size:$('size').value,
    seed:Number($('seed').value),points:state.points||[],entry:entry||(preset?{op:'preset',id:preset}:null)},
    '检查工程并启动隔离对局');
}
function chooseNew(){
  const add=$('newKind').value==='stage';
  $('volumeLine').hidden=!add;$('previousLine').hidden=!add;$('stageHint').hidden=!add;$('bookHint').hidden=add;
  label('newTitleLabel',add?'关卡名称':'战役标题');
  label('newIdLabel',add?'本关目录与关卡 ID':'独立工程目录与战役 ID');
  $('newId').maxLength=add?24:32;$('newId').placeholder=add?'如　east-gate':'如　polar-night';
  label('newError','');
}
$('newKind').onchange=chooseNew;
$('create').onclick=()=>{
  if(!confirmDraft())return;
  $('volumeInput').value='';
  setOptions('previous',meta.stages||[],meta.stage);
  $('newKind').options[1].disabled=!meta.stage||(meta.stages||[]).length>=128;
  $('newKind').value='book';chooseNew();$('newBook').showModal();
};
$('cancelCreate').onclick=()=>$('newBook').close();
$('confirmCreate').onclick=async()=>{
  const add=$('newKind').value==='stage',id=$('newId').value.trim(),title=$('newTitle').value.trim();
  $('confirmCreate').disabled=true;
  const result=add?await execute('chapter',{id,title,previous:$('previous').value,volume:$('volumeInput').value.trim()},'检查全卷并添加关卡'):
    await execute('new',{project:id,title},'生成独立战役');
  $('confirmCreate').disabled=false;
  if(result){
    $('newBook').close();focusFile=base=savedText='';$('source').value='';label('filename','');
    $('newTitle').value=$('newId').value='';
    $('preset').value='';label('where','');switchTab('director');fileList();sourceChanged();
    if(add){switchTab('editor',false);await loadFile('Missions/'+id+'/mission.lua');}
  }else label('newError',problem);
};
function projectChanged(){
  if(!confirmDraft()){setup();return;}
  focusFile=base=savedText='';$('source').value='';label('filename','');sourceChanged();
  execute('select',{project:$('project').value},'打开工程',()=>switchTab('director'));
}
async function changeStage(){
  const stage=$('stage').value,other=stage!==meta.stage;
  if(other&&!confirmDraft()){setup();return;}
  const result=await execute('choose',{stage,difficulty:$('difficulty').value},'切换排练关卡');
  if(!result){setup();return;}
  if(other){
    focusFile=base=savedText='';$('source').value='';label('filename','');label('where','');
    $('preset').value='';sourceChanged();fileList();
    if(tab==='editor')switchTab('editor');
  }
}
each('[data-tab]',b=>b.onclick=()=>switchTab(b.dataset.tab));
each('[data-send]',b=>b.onclick=()=>send(b.dataset.send));
$('stage').onchange=$('difficulty').onchange=changeStage;
$('project').onchange=projectChanged;
$('watch').onchange=()=>execute('watch',{enabled:$('watch').checked});
$('start').onclick=()=>start();
$('stop').onclick=()=>{if(!state.state?.slots?.length||confirm('结束排练将清除本局检查点，继续吗？'))execute('stop',{},'结束排练');};
$('gear').onclick=()=>$('settings').showModal();
$('acceptSettings').onclick=()=>{if($('seed').value&&$('seed').reportValidity())$('settings').close();};
$('apply').onclick=()=>execute('apply',{},'检查改动并尝试重载');
$('check').onclick=()=>execute('check',{},'检查所有关卡');
$('export').onclick=()=>{
  if(dirty())return report('请先保存或放弃草稿，导出只读取已保存的源文件。',true);
  execute('export',{},'组装全卷并独立校验',()=>{
    const pkg=state.build;
    label('pkgInfo',pkg.volumes+' 卷 · '+pkg.stages+' 关 · 复用 '+pkg.reused+' 关 · '+(pkg.bytes/1048576).toFixed(2)+' MiB · 不含排练插件');
    label('pkgPath',pkg.file);label('hashText','SHA-256　'+pkg.sha);label('copy','复制路径');$('published').showModal();
  });
};
$('copy').onclick=async()=>{try{await navigator.clipboard.writeText(state.build.file);label('copy','已复制');}catch{label('copy','请选中路径复制');}};
$('done').onclick=()=>$('published').close();
$('query').oninput=renderNodes;
$('filter').oninput=logs;
$('follow').onclick=()=>{follow=true;oldKey='';$('query').value='';refresh(true);};
$('step').onclick=()=>execute('step');
$('pause').onclick=()=>execute(state.state?.paused?'play':'pause');
for(const k of ['next','again','cut'])$(k).onclick=()=>send(k);
$('jump').onclick=()=>{
  follow=true;
  if(state.live)send('jump',selected);else start({op:'jump',id:selected});
};
$('toggleBreak').onclick=()=>togglePin(selected);
$('clear').onclick=()=>setPoints([]);
$('kind').onchange=()=>{
  const k=$('kind').value;
  $('field').hidden=k!=='field';$('bpFlag').hidden=k!=='flag';
  $('threshold').value=k==='frame'?(state.state?.frame||0)+120:1;
};
$('add').onclick=()=>{
  const kind=$('kind').value;
  const id=kind==='flag'?$('bpFlag').value:kind==='field'?$('field').value.trim():undefined;
  if(!$('threshold').value)return report('请输入断点值',true);
  const value=Number($('threshold').value);
  const items=state.points||[];
  if(!items.some(p=>p.kind===kind&&p.id===id&&p.value===value))setPoints([...items,{kind,id,value}]);
};
$('slots').onchange=renderSlots;
$('capture').onclick=()=>{
  const slot=Number($('slots').value);
  if(!state.state?.slots?.some(s=>s.id===slot)||confirm('覆盖本局检查点 '+slot+'？'))execute('capture',{slot},'保存检查点');
};
$('restore').onclick=()=>execute('restore',{slot:Number($('slots').value)},'还原检查点');
$('watchAll').onclick=()=>switchTab('history');
$('editNode').onclick=()=>{
  const p=pages.find(n=>n.id===selected);
  if(!p)return;
  switchTab('editor',false);loadFile(p.source,p.id);
};
$('save').onclick=save;
$('reopen').onclick=()=>loadFile(focusFile);
$('format').onclick=()=>{
  try{$('source').value=JSON.stringify(JSON.parse($('source').value),null,2)+'\n';sourceChanged();}
  catch(e){report('JSON 格式错误 · '+e.message,true);}
};
$('source').oninput=sourceChanged;
$('source').onkeyup=$('source').onclick=showPosition;
$('source').onscroll=()=>{$('lines').scrollTop=$('source').scrollTop;};
$('source').onkeydown=e=>{
  if(e.key==='Tab'&&!e.shiftKey){
    e.preventDefault();const t=$('source');t.setRangeText('    ',t.selectionStart,t.selectionEnd,'end');sourceChanged();
  }
};
$('locate').onclick=()=>{
  const text=$('issue').textContent;
  const file=state.files?.find(f=>text.includes(f));
  const line=(text.match(/第 (\d+) 行/)||[])[1];
  switchTab('editor',false);
  if(file&&file!==focusFile)loadFile(file,'',Number(line));
  else if(focusFile&&line)goLine($('source').value.split('\n').slice(0,+line-1).reduce((v,t)=>v+t.length+1,0));
  else $('source').focus();
};
document.addEventListener('keydown',e=>{
  if($('rulesDialog').open)return;
  if(e.ctrlKey&&e.key.toLowerCase()==='s'&&tab==='editor'){e.preventDefault();save();}
  if(!state.live||document.querySelector('dialog[open]'))return;
  if(e.key==='F8'||e.key==='F10'){e.preventDefault();if(!e.repeat)$(e.key==='F8'?'pause':'step').click();}
});
$('exit').onclick=async()=>{
  if(busy||!confirmDraft()||state.live&&!confirm('退出排练台将结束本局并关闭游戏，确定退出？'))return;
  try{
    if(state.qa?.running&&!confirm('退出将于本场结束后停止测试，保留已有报告。继续吗？'))return;
    await api('exit');closed=true;
    label('status','已退出');label('notice','本机服务已停止，可以关闭本页。');
    each('button,select,input,textarea',e=>e.disabled=true);
  }catch(e){report(e.message,true);}
};
window.addEventListener('beforeunload',e=>{if(dirty()||$('rulesDialog').open&&$('rulesDialog').dataset.changed==='1'){e.preventDefault();e.returnValue='';}});
window.addEventListener('pagehide',()=>{
  if(!closed)fetch('call',{method:'POST',keepalive:true,headers:{'Content-Type':'application/json','X-Story-Editor':'1'},body:JSON.stringify({action:'leave'})}).catch(()=>{});
});
(async function tick(){await pull();if(!closed)setTimeout(tick,offline?2000:document.hidden?2400:state.live?310:850);})();

// Campaign tools. Keep the independent test job and the editable rehearsal apart.
let catalog=null,catalogProject='',auditSerial=0,auditKey='',formKey='',qaKey='',shelfKey='';
const yesNo=v=>typeof v==='boolean'?v?'是':'否':v;
const chapterName=id=>(meta.stages||[]).find(([k])=>k===id)?.[1]||id;
const showRule=tests=>(tests||[]).map(c=>(catalog?.variables?.[c.key]?.title||c.key)+' '+
  ({ge:'≥',le:'≤',lt:'<',gt:'>',ne:'≠',eq:'='}[c.op||'eq']||'=')+' '+yesNo(c.value)).join(' 且 ');
const canEdit=path=>Boolean(path&&state.files?.includes(path));
function goSource(path,line=0,needle=''){
  if(!canEdit(path))return report('请在工程目录检查 '+path,true);
  switchTab('editor',false);loadFile(path,needle,line);
}
function bookSection(name){
  each('#bookTabs button',b=>b.classList.toggle('chosen',b.dataset.section===name));
  each('.bookSection',item=>item.hidden=item.id!==name);
}
function entry(title,sub,cls=''){
  const row=node('div','bookRow '+cls);
  row.append(node('strong','',title));
  if(sub)row.append(node('div','hint',sub));
  return row;
}
function issueLink(v){
  const cls=v.severity==='error'?'bad':'warn';
  const row=entry(v.message,[chapterName(v.stage),v.file,v.node,v.line?'第 '+v.line+' 行':''].filter(Boolean).join(' · '),cls);
  if(canEdit(v.file))row.append(button('定位 ↗',()=>goSource(v.file,v.line,v.line>1?'':v.node),'light'));
  return row;
}
function listChapters(){
  const box=$('chapters'),pick=$('volumes').value;
  box.replaceChildren();
  for(const [i,s] of (catalog?.stages||[]).entries()){
    if(pick&&pick!=='v'+s.volume)continue;
    const btn=button('',()=>{
      if(!state.live&&!busy&&s.stage!==meta.stage){
        $('stage').value=s.stage;changeStage();
      }
    },'chapter'+(meta.stage===s.stage?' current':''),s.stage);
    btn.disabled=!!state.live;
    btn.append(node('span','ordinal',pad(i+1)));
    const detail=node('div');
    detail.append(node('strong','',s.title),node('div','hint',[s.volume,s.hidden?'隐藏关':'',s.finale?'终章':'',s.nodes+' 节点'].filter(Boolean).join(' · ')));
    const req=[...(s.requires||[]).map(chapterName),showRule(s.when)].filter(Boolean);
    if(req.length)detail.append(node('div','bookReq','解锁　'+req.join(' ＋ ')));
    btn.append(detail);box.append(btn);
  }
  if(!box.childElementCount)box.append(empty('暂无可读取的关卡，请检查资源。'));
}
function listMemory(){
  const here=chapterName(meta.stage)||'本关';
  label('memoryTitle',here+' · 排练起始值');
  const box=$('fields'),endings=$('endingRules');
  const key=JSON.stringify([state.project,meta.stage,meta.story,meta.storyVariables]);
  if(key!==formKey){
    formKey=key;box.replaceChildren();
    for(const [k,v] of Object.entries(meta.storyVariables||{})){
      const row=node('label','bookVar'),head=node('div'),flag=typeof v.default==='boolean';
      const val=meta.story?.[k]??v.default;
      const field=node(flag?'select':'input');
      head.append(node('strong','',v.title),node('div','hint',k));
      if(flag)setOptions(field,[['true','是'],['false','否']],String(val));
      else{
        field.type='number';field.min=v.min??-1000000;field.max=v.max??1000000;
        field.step='1';field.required=true;field.value=val;
        field.title='整数　'+field.min+' 至 '+field.max;
      }
      field.dataset.variable=k;
      field.setAttribute('aria-label',v.title);
      row.append(head,field);box.append(row);
    }
    if(!box.childElementCount)box.append(empty('在 flow.json 的 story.variables 中声明可跨关保存的剧情值。'));
  }
  endings.replaceChildren();
  for(const [i,e] of (catalog?.endings||[]).entries()){
    const row=entry(pad(i+1)+'　'+e.title,showRule(e.when)||'其余情况');
    row.append(button('查看规则 ↗',()=>goSource('flow.json',0,e.id),'light'));
    endings.append(row);
  }
  if(!endings.childElementCount)endings.append(node('p','hint','未设置多结局，按关卡通关处理。'));
}
function listLibrary(){
  const box=$('library'),people={...(catalog?.cast||{}),...meta.roles};
  box.replaceChildren();
  if(canEdit('Library/characters.json')){
    box.append(button('编辑角色库',()=>editCampaign('cast'),'light editVariables'));
  }
  box.append(node('p','bookLead','本关 '+Object.keys(meta.roles||{}).length+' 位 · 每关最多 12 位'));
  for(const [k,v] of Object.entries(people)){
    const refs=catalog.stages.filter(s=>s.roles.includes(k)).map(s=>s.title);
    const el=entry(v.name||k,[k,v.role,refs.length?refs.join('、'):'未使用'].filter(Boolean).join(' · '));
    const path=catalog.cast?.[k]?'Library/characters.json':'Plugins/Radio/game.json';
    if(canEdit(path))el.append(button('角色资料 ↗',()=>goSource(path,0,k),'light'));
    box.append(el);
  }
  if(!Object.keys(people).length)box.append(empty('角色库为空。'));
}
function listInventory(){
  const box=$('inventory'),c=catalog.counts||{},issues=catalog.issues||[];
  box.replaceChildren(node('p','bookLead',issues.length?'检查信息 · '+issues.length:'静态检查未发现异常'));
  for(const i of issues)box.append(issueLink(i));
  box.append(node('p','bookLead','未使用 · '+(c.unused||0)));
  for(const r of catalog.unused||[]){
    const row=entry(r.name,r.type+(r.bytes?' · '+(r.bytes/1024).toFixed(1)+' KiB':''));
    if(canEdit(r.file))row.append(button('定位 ↗',()=>goSource(r.file,0,r.name),'light'));
    box.append(row);
  }
  box.append(node('p','bookLead','已引用素材 · '+(c.media||0)));
  for(const [file,stages] of Object.entries(catalog.used||{}))box.append(entry(file,stages.map(chapterName).join('、')));
  for(const r of catalog.stages||[])if(r.filters?.length)box.append(entry(r.filters.join('、'),r.title+' · 外部滤镜'));
  if((c.unused||0)>120||(c.media||0)>100)box.append(node('p','hint','列表已截取，详见测试报告。'));
}
async function loadCampaign(force=false){
  const key=state.project+'|'+state.version;
  if(!state.project||(!force&&key===auditKey))return;
  auditKey=key;
  const which=++auditSerial;
  if(catalogProject!==state.project){
    catalog=null;catalogProject=state.project;
    $('volumes').replaceChildren();delete $('volumes').dataset.list;
    for(const id of ['chapters','library','inventory','endingRules'])$(id).replaceChildren();
    bookSection('memory');
  }
  label('bookStats','正在读取工程…');
  try{
    const v=await api('audit');
    if(which!==auditSerial||catalogProject!==state.project)return;
    catalog=v;
    const c=v.counts||{},problems=(v.issues||[]).filter(i=>i.severity==='error').length;
    label('bookStats',problems?problems+' 处错误 · 请查看资源检查':
      (c.volumes||1)+' 卷　'+(c.stages||0)+' 关　'+(c.nodes||0)+' 节点　'+(c.choices||0)+' 抉择');
    setOptions('volumes',[['','全部卷册'],...(v.volumes||[]).map(x=>['v'+x,x||'未分卷'])]);
    listChapters();listMemory();listLibrary();listInventory();
    qaKey='';refreshCampaign();
    if(problems)bookSection('inventory');
  }catch(e){
    if(which===auditSerial){auditKey='';label('bookStats','读取失败');report(e.message,true);}
  }
}

function refreshCampaign(changed=false){
  const t=state.qa||{},active=!!t.running;
  $('testAll').disabled=active||state.live;
  label('testAll',active?'测试中 · '+(t.count||0):'全战役测试');
  for(const id of ['project','create'])$(id).disabled=active||state.live;
  for(const id of ['check','export','start'])$(id).disabled=active;
  const hasFields=Object.keys(meta.storyVariables||{}).length;
  $('useStory').disabled=active||state.live||!hasFields;
  $('resetStory').disabled=active||state.live||!hasFields;
  if(tab!=='campaign')return;
  if(changed)loadCampaign();
  const historyKey=[state.project,t.id,active].join('|');
  if(shelfKey!==historyKey){
    shelfKey=historyKey;$('qaHistory').hidden=true;
    if(!active&&state.project)readHistory(historyKey,t.id);
  }
  $('oldRun').hidden=active||!(t.count>40);
  $('battleIndex').max=t.count||1;
  $('retestIndex').disabled=state.live;
  each('#fields [data-variable],#chapters .chapter',el=>el.disabled=!!state.live);
  const status=t.stopping?'stopping':t.status||'ready';
  const names={ready:'待测试',running:'后台运行',stopping:'即将停止',cancelled:'已停止',stopped:'已停止',passed:'通过',failed:'未通过',partial:'有遗漏'};
  label('qaState',names[status]||status);
  $('qaState').className='tag '+status;
  label('qaMessage',t.message||'用独立测试档位静音运行，不改动玩家进度。');
  const stats=t.coverage,summary=[];
  if(t.id){
    summary.push((t.passed||0)+' / '+t.count+' 场符合预期',t.routes+' 条完整路线');
    if(active&&t.queued)summary.push('待测 '+t.queued+' 条');
    if(stats)summary.push('选项 '+stats.verifiedChoices+' / '+stats.choices,stats.endings.length+' 种结局');
  }
  label('qaFacts',summary.join('　'));
  $('qaLinks').hidden=!t.file||active;
  $('halt').hidden=!active;$('halt').disabled=!!t.stopping;
  $('editPlan').disabled=!canEdit('QA.json');
  $('editPlan').title=$('editPlan').disabled?'未设置 QA.json，将使用默认方案':'编辑 QA.json';
  const key=JSON.stringify([state.project,t.id,status,t.count,t.passed,t.checks,t.issues,t.recent?.at(-1),state.live]);
  if(qaKey===key)return;
  qaKey=key;
  const rows=$('qaRows'),prior=rows.scrollTop;
  rows.replaceChildren();
  if(!t.id){
    for(const [title,sub] of [
      ['01　检查工程引用','依赖关系、剧情节点、信号、角色和素材。'],
      ['02　从首关开始实测','按实际出现的选择探索路线，逐关重开检查进度。'],
      ['03　核对关键结果','按方案复查跳读、重玩、读档、关键角色阵亡和自定义情境。']
    ])rows.append(entry(title,sub));
    rows.append(node('p','hint qaTip','点击上方「全战役测试」开始。测试使用已保存的工程快照，耗时取决于路线数量。'));
  }
  for(const i of t.issues||[])rows.append(issueLink(i));
  for(const r of [...(t.checks||[])].reverse())rows.append(entry(
    (r.kind==='save'?'存读档':'阵亡分支')+'　'+chapterName(r.stage),r.ok?'通过':r.error||'检查中…',r.ok?'good':r.error?'bad':''));
  for(const r of [...(t.recent||[])].reverse()){
    const end=catalog?.endings?.find(e=>e.id===r.ending)?.title||r.ending;
    const line=[r.label,({won:'胜利',lost:'战败'})[r.outcome]||r.outcome||'进行中',r.frames?r.frames+' 帧':'',end].filter(Boolean).join(' · ');
    const row=entry(pad(r.index)+'　'+chapterName(r.stage),line,r.ok?'good':r.error?'bad':'');
    if(r.error)row.append(node('p','hint error',r.error));
    const picks=Object.entries(r.choices||{}).map(([k,v])=>catalog?.stages?.find(s=>s.stage===r.stage)?.choices?.[k]?.[v-1]||k+' '+v);
    if(picks.length)row.append(node('p','hint bookPicks',picks.join(' → ')));
    if(Object.keys(r.story||{}).length){
      const details=node('details');
      details.append(node('summary','','结算变量'));
      for(const [k,v] of Object.entries(r.story))details.append(node('div','hint',(meta.storyVariables?.[k]?.title||k)+'　'+yesNo(v)));
      row.append(details);
    }
    if(!active&&!state.live)row.append(button('复测路线',()=>testCampaign(r.index),'light','在当前已保存的工程上，从首关重走本场路线'));
    rows.append(row);
  }
  if(t.count>40)rows.append(node('p','hint qaTip','这里列出最近 40 场。完整记录见报告。'));
  rows.scrollTop=prior;
}
async function testCampaign(index=null){
  if(busy||state.live||state.qa?.running)return;
  if(dirty())return report('请先保存草稿，实机测试使用磁盘上的工程。',true);
  switchTab('campaign');qaKey='';
  await execute('qa',index?{index,current:true}:{},'准备独立测试档位');
}
async function readHistory(key,current){
  try{
    const list=await api('historyQA');
    if(key!==shelfKey||!list.length)return;
    const options=list.map(r=>[r.id,r.created+'　'+(r.mode==='reproduce'?'复测':'全战役')+' · '+r.passed+'/'+r.count]);
    setOptions('pastRuns',options,current||list[0].id);
    $('qaHistory').hidden=false;
  }catch(e){if(key===shelfKey)report(e.message,true);}
}
$('openQA').onclick=()=>execute('showQA',{id:$('pastRuns').value},'读取实机记录');
$('retestIndex').onclick=()=>{if($('battleIndex').reportValidity())testCampaign($('battleIndex').valueAsNumber);};
each('#bookTabs button',b=>b.onclick=()=>bookSection(b.dataset.section));
$('scanBook').onclick=()=>loadCampaign(true);
$('volumes').onchange=listChapters;
$('flowFile').onclick=()=>goSource('flow.json');
$('editPlan').onclick=()=>editCampaign('plan');
$('testAll').onclick=()=>testCampaign();
$('halt').onclick=()=>execute('cancelQA',{},'等待本场结束');
$('copyReport').onclick=async()=>{
  try{await navigator.clipboard.writeText(state.qa.file);report('报告路径已复制');}
  catch{prompt('报告路径',state.qa.file);}
};
$('useStory').onclick=()=>{
  const values=Object.create(null);
  for(const field of $('fields').querySelectorAll('[data-variable]')){
    if(!field.reportValidity())return;
    values[field.dataset.variable]=field.tagName==='SELECT'?field.value==='true':field.valueAsNumber;
  }
  execute('previewStory',{stage:meta.stage,values},'验证本关起始值');
};
$('resetStory').onclick=()=>{
  formKey='';
  execute('previewStory',{stage:meta.stage,values:{}},'恢复本关预设',listMemory);
};
