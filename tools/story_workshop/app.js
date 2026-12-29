(() => {
'use strict';
const $=id=>document.getElementById(id), S=Story, boot=JSON.parse($('seed').textContent);
let project=S.structure(boot.project), avail=new Set(boot.files), src=boot.base, root=null;
let durations=boot.durations||{},points=boot.waypoints||{},maps=boot.maps||{};
const shotNames={0:'基地原点',1:'敌方前哨',2:'冰隙车队',3:'十七站指挥部',4:'北门防区',5:'冰隙哨所',6:'进站公路',7:'心灵中继',8:'北门外侧',9:'东坡',12:'雪原上空'};
let mapContext='',lastStage='';
const shotTitle=k=>{
  const name=mapContext==='project/polar.map'?shotNames[k]:'';
  return k+(name?'  '+name:'')+(points[k]?'  ('+points[k].join(', ')+')':'');
};
let tab='nodes', id=project.radio.hud.nodes.find(n=>n.op==='line')?.id || project.radio.hud.start;
let filter='', undo=[], redo=[], urls=new Map(), rawSource={}, clean=JSON.stringify(project), baseline=S.clone(project);
let issues=[], timer, typingGroup=null, test=null, activeAudio=null, locked=false;
const h=()=>project.radio.hud, g=()=>project.goals.hud, map=()=>project.flow.stages[0];
const node=key=>h().nodes.find(n=>n.id===key);
const esc=v=>String(v??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const eq=(a,b)=>JSON.stringify(a)===JSON.stringify(b);
const num=x=>String(x).padStart(2,'0');
const tabs={nodes:'剧本',cast:'角色',bubbles:'气泡',goals:'任务',meta:'关卡'};
const option=(v,label,sel)=>'<option value="'+esc(v)+'"'+(String(v)===String(sel)?' selected':'')+'>'+esc(label)+'</option>';
const opts=(items,sel)=>Object.entries(items).map(([v,s])=>option(v,s,sel)).join('');
const nav=(cmd,name,cls='small',extra='',title='')=>'<button type="button" data-do="'+cmd+'" data-v="'+esc(extra)+'" class="'+cls+'"'+(title?' title="'+esc(title)+'"':'')+'>'+esc(name)+'</button>';
const empty=s=>'<p class="note">'+esc(s)+'</p>';
const block=(title,body)=>'<section class="block">'+(title?'<h2>'+esc(title)+'</h2>':'')+body+'</section>';
const grid=(a,b)=>'<div class="fields">'+a+b+'</div>';
const gap=html=>'<div class="space">'+html+'</div>';
const label=(name,field,tip='')=>'<label class="field"><span class="label">'+esc(name)+(tip?'<small>'+esc(tip)+'</small>':'')+'</span>'+field+'</label>';
const input=(key,v,kind='text',extra='')=>'<input type="'+kind+'" data-bind="'+key+'" value="'+esc(v)+'" '+extra+'>';
const textField=(name,key,v,max,lines=0)=>'<label class="field"><span class="label">'+esc(name)+'<small data-count="'+key+'" data-max="'+max+'">'+S.len(v)+' / '+max+'</small></span>'+
  (lines?'<textarea rows="'+lines+'" class="dialogText" data-bind="'+key+'">'+esc(v)+'</textarea>':input(key,v))+'</label>';
const pick=(key,items,v)=>'<select data-bind="'+key+'">'+opts(items,v)+'</select>';
const tick=(key,v,title)=>'<label class="check"><input type="checkbox" data-bind="'+key+'"'+(v?' checked':'')+'>'+esc(title)+'</label>';
const kindTag=op=>'<span class="type '+op+'">'+S.kinds[op]+'</span>';
const go=(name,key,v)=>'<div class="field"><span class="label">'+esc(name)+'</span><div class="inline"><select data-bind="'+key+'">'+
  (!node(v)?option(v,'缺少节点 '+(v||''),v):'')+h().nodes.map((n,i)=>option(n.id,num(i+1)+'  '+n.id+'  ·  '+String(S.short(n)).slice(0,12),v)).join('')+
  '</select>'+nav('goto','↗','small',v,'转到目标节点')+'</div></div>';
const asset=f=>S.file(f)&&avail.has(f)?(urls.get(f)||(src && boot.assets[f])||src+encodeURIComponent(f)):'';
const portrait=c=>c && project.layout.find(x=>x.id===c.portrait&&x.kind==='image')?.image;
const seconds=frames=>(frames*(h().frameMs||32)/1000).toFixed(1)+' 秒';
function flash(msg){
  $('toast').textContent=msg;$('toast').style.display='block';clearTimeout(timer);
  timer=setTimeout(()=>$('toast').style.display='none',4200);
}
function stopAudio(){
  if(activeAudio){activeAudio.pause();activeAudio.removeAttribute('src');activeAudio=null}
  document.querySelectorAll('[data-do="play"]').forEach(b=>b.textContent=b.dataset.label||'试听');
}
function play(file,button) {
  const last=activeAudio?.dataset.file;
  stopAudio();
  if(last===file)return;
  const url=asset(file);
  if(!url||!S.voice(file)){flash('找不到本地配音 '+file);return}
  const a=activeAudio=new Audio(url);
  a.dataset.file=file;a.volume=.78;
  button.dataset.label=button.textContent;button.textContent='停止';
  function ended(){if(activeAudio===a)stopAudio()}
  a.onended=ended;
  a.play().catch(()=>{if(activeAudio===a){ended();flash('无法播放。请打开工程文件夹并检查 WAV 文件。')}});
}
function changed(){return JSON.stringify(project)!==clean}
function snapshot(){return {project:S.clone(project),tab,id}}
function checkpoint(group=null){
  if(group===null||group!==typingGroup){undo.push(snapshot());if(undo.length>60)undo.shift()}
  redo=[];typingGroup=group;
}
function restore(from,to){
  if(!from.length||locked)return;
  stopAudio();to.push(snapshot());
  ({project,tab,id}=from.pop());filter='';typingGroup=null;draw(true);
}
function goTab(t,key){
  stopAudio();typingGroup=null;
  if(t!==tab||key!==undefined)filter='';
  tab=t;id=key||first();
  draw(true);
}
function first(){return tab==='nodes'?h().start:tab==='cast'?Object.keys(h().cast)[0]:tab==='bubbles'?phrases()[0]?.id:tab==='goals'?g().goals[0]?.id:'flow'}
function status(){
  const dirty=changed();
  $('chapter').textContent=boot.inspection?boot.inspection.title:project.flow.title;
  $('origin').textContent=(dirty?'●  未保存  ·  ':'')+(root?root.name:src?'内置样例':'已导入的副本');
  $('undo').disabled=!undo.length||locked;$('redo').disabled=!redo.length||locked;
  $('save').disabled=locked;
  if(boot.inspection){
    $('origin').textContent=(dirty?'临时更改 · ':'')+boot.inspection.project+' · 单关试读副本';
    $('save').textContent='导出试读副本';
    $('open').hidden=true;
    $('more').hidden=true;
  }
  $('battle').disabled=locked||!project.tactics;
  $('battle').title=project.tactics?'编排区域、路线、演员和战场对白':'当前工程未安装 story.tactics 模块';
  $('summary').textContent=h().nodes.length+' 节点　'+h().nodes.filter(n=>n.op==='choice').length+' 决策　'+phrases().length+' 气泡　'+g().goals.length+' 目标　'+h().nodes.filter(n=>n.voice).length+' 句配音';
  $('hint').textContent=root?'Ctrl + S  保存到已打开的工程':'单机离线编辑　打开 Storywatch 文件夹可直接保存';
  if(boot.inspection)$('hint').textContent='此页仅供试读。正式修改请回到排练台，保存后刷新本页。';
  $('check').textContent=issues.length?'检查剧本  ·  '+issues.length:'✓  剧本检查';
  document.title=(dirty?'* ':'')+project.flow.title+' · Oreo 剧情工坊';
}
function sidebar(){
  $('tabs').innerHTML=Object.entries(tabs).map(([k,t])=>nav('tab',t,k===tab?'sel':'',k)).join('');
  const t=tab==='nodes';
  $('toolbar').innerHTML=(tab==='meta'?'':'<input type="search" placeholder="'+(t?'查找对白、角色或编号':'搜索'+tabs[tab])+'" aria-label="查找" id="search" value="'+esc(filter)+'">')+
    '<div class="spread"><b>'+(t?'演出顺序':tab==='cast'?'通讯名录':tab==='bubbles'?'战场气泡':tab==='goals'?'目标顺序':'基本设置')+'</b><span id="total"></span></div>';
  if($('search'))$('search').oninput=e=>{filter=e.target.value;entries()};
  $('addArea').innerHTML= t?'<select id="newKind" aria-label="新节点类型">'+opts(S.kinds,'line')+'</select>'+nav('add','＋ 插入','primary'):
    tab==='meta'?'':nav('add','＋ 新建'+tabs[tab],'primary');
}
function entries(){
  const all=tab==='nodes'?h().nodes.map(n=>({id:n.id,title:n.op==='line'||n.op==='choice'?h().cast[n.who]?.name:n.id,desc:S.short(n),tag:kindTag(n.op)})):
    tab==='cast'?Object.entries(h().cast).map(([id,c])=>({id,title:c.name,desc:c.role})):
    tab==='bubbles'?phrases().map(b=>({id:b.id,title:b.speaker||'无署名',desc:b.text})):
    tab==='goals'?g().goals.map(g=>({id:g.id,title:g.kind==='main'?'主线':'支线',desc:g.title})):
    [{id:'flow',title:'战役资料',desc:project.flow.title},{id:'timing',title:'演出与时间',desc:'起点、自动播放、逐字速度'},{id:'flags',title:'初始变量',desc:'分支判断与默认值'}];
  const q=filter.trim().toLowerCase();let total=0;
  $('entries').innerHTML=all.map((o,i)=>{
    if(q&&!(o.id+' '+o.title+' '+o.desc).toLowerCase().includes(q))return '';
    ++total;
    const invalid=issues.some(x=>x.tab===tab&&x.id===o.id&&!x.warn);
    return '<button class="entry'+(o.id===id?' sel':'')+'" data-do="select" data-v="'+esc(o.id)+'" title="'+esc(o.id)+'"'+(invalid?' data-bad="1"':'')+'><span class="counter">'+num(i+1)+'</span><span class="info"><span class="row">'+(o.tag||'')+'<strong class="ellipsis">'+esc(o.title)+'</strong>'+(tab==='nodes'&&o.id===h().start?'<span class="kicker">起点</span>':'')+'</span><span class="desc">'+esc(o.desc)+'</span></span></button>';
  }).join('')||'<div class="block">未找到匹配内容</div>';
  $('total').textContent=total+' / '+all.length;
}
function heading(title,kicker,actions=''){
  return '<div class="heading"><div class="caption">'+kicker+'</div><div class="spread"><h1>'+esc(title)+'</h1><div class="actions">'+actions+'</div></div></div>';
}
function duration(n,name='停留帧数'){
  return label(name,input('n.frames',n.frames??90,'number','min="1" max="54000"'),'约 '+seconds(n.frames??90));
}
function speaker(n){
  return label('说话人',pick('n.who',Object.fromEntries(Object.entries(h().cast).map(([k,c])=>[k,c.name])),n.who));
}
function voice(n){
  const names=Array.from(avail).filter(S.voice).sort();
  if(n.voice&&!names.includes(n.voice))names.unshift(n.voice);
  const duration=durations[n.voice];
  return '<div class="field"><span class="label">对白文件<small>'+(duration?'配音 '+duration.toFixed(2)+' 秒':'本地 WAV')+'</small></span><div class="inline">'+
    pick('n.voice',{'':'仅字幕',...Object.fromEntries(names.map(f=>[f,f]))},n.voice||'')+(n.voice?nav('play','试听','small',n.voice):'')+
    (duration&&n.op==='line'?nav('sync','匹配时长','small','','设为配音时长加 0.4 秒余量'):'')+'</div></div>';
}
// The projection is edited locally. Neither the scrubber nor the selected
// key is part of the campaign graph or the simulation.
let focusKey={id:null,kind:'camera',index:0};
const weatherPreset={returning:'北门 · 余雪',clear:'放晴'};
const frostParams={veil:'风雪雾幕',power:'中继熄灯',pulse:'信号干扰',vignette:'镜头暗角'};
const defaultPoint=()=>Number(Object.keys(points)[0]||0);
const wpSelect=(path,v)=>Object.keys(points).length?
  pick(path,Object.fromEntries(Array.from(new Set([...Object.keys(points),String(v)]),i=>[i,shotTitle(i)])),v):
  input(path,v,'number','min="0"');
function shotMode(n){
  const list={legacy:'单次定位',...S.shotModes};
  if(n.op==='choice')delete list.movie;
  return label('播放模式',pick('shotMode',list,n.shot?.mode||'legacy'));
}
function keyEditor(n){
  const s=n.shot,end=S.shotLength(n);
  if(focusKey.id!==id||s.mode==='radio')focusKey={id,kind:s.camera?.length&&s.mode!=='radio'?'camera':'weather',index:focusKey.id===id&&focusKey.kind==='weather'?focusKey.index:0};
  const kind=focusKey.kind,cam=kind==='camera';
  const selected=s[kind]||[];
  const i=focusKey.index=Math.max(0,Math.min(focusKey.index,selected.length-1));
  const k=selected[i],path='n.shot.'+kind+'.'+i+'.';
  const value=(name,v,min,max,hint='',extra='')=>input(path+name,v??'','number','min="'+min+'" max="'+max+'" placeholder="'+esc(hint)+'" '+extra);
  const add=selected.length<64?nav('keyAdd','＋ 添加','small',kind):'';
  const lanes=['camera','weather'].filter(key=>s.mode!=='radio'||key!=='camera').map(key=>{
    const active=key===kind, rows=s[key]||[];
    const markers=rows.map((f,j)=>'<button type="button" class="stamp'+(active&&j===i?' current':'')+
      '" data-do="keyPick" data-v="'+key+':'+j+'" title="'+esc(seconds(f.at))+'">'+esc(f.at)+'</button>').join('');
    return '<div class="lane'+(active?' active':'')+'">'+nav('keyPick',key==='camera'?'镜头':'环境','laneName',key+':0')+
      '<div class="stamps">'+(markers||nav('keyAdd','＋ 添加第一帧','quiet',key))+'</div></div>';
  }).join('');
  let body=grid(shotMode(n),label('演出时长',input('n.shot.frames',s.frames??'','number','min="1" max="5400" placeholder="跟随节点 · '+esc(n.frames||90)+'"'),seconds(end)));
  if(s.mode!=='radio')body+=gap(tick('n.shot.keep',!!s.keep,'交接时保留落点，恢复玩家缩放'));
  body+=gap(label('本地滤镜',input('n.shot.filter',s.filter||'','text','placeholder="可选，例如 polar-signal.wgsl"'), 'RenderFilters 内的文件名'));
  body+='<div class="shotTrack">'+lanes+'</div>';
  const fitting=nav('fit','适配时长','quiet','','按比例调整两个轨道的关键帧');
  body+='<div class="spread"><b>'+(cam?'镜头':'环境')+' · '+(k?'关键帧 '+num(i+1):'尚未添加')+'</b><div class="actions">'+
    fitting+add+(k?nav('keyRemove','删除','quiet danger',kind):'')+'</div></div>';
  if(!k)return block('分镜与环境',body);
  body+=gap(grid(label('相对帧号',value('at',k.at,0,end,'',i?'':'readonly'),seconds(k.at)),
             label('进入此帧',pick(path+'curve',S.curves,k.curve||'smooth'))));
  if(cam){
    body+=gap(grid(label('定位路径点',wpSelect(path+'waypoint',k.waypoint)),label('跟随单位',pick(path+'subject',
      {0:'固定位置',...subjects()},k.subject||0))));
    body+=gap(grid(label('横向偏移',value('x',k.x,-4096,4096,0)),label('纵向偏移',value('y',k.y,-4096,4096,0))));
    body+=gap(grid(label('缩放 %',value('zoom',k.zoom,50,400,100,k.playerZoom?'disabled':'')),tick(path+'playerZoom',!!k.playerZoom,'使用玩家缩放')));
    body+=gap(empty('偏移以世界像素计，向右、向下为正。单位离场或尚未绑定时切回定位路径点。'));
  }else{
    const skies=h().skies||{};
    body+=gap(label('环境预设',pick(path+'sky',{'':'沿用上一帧',...Object.fromEntries(Object.keys(skies).map(key=>[key,weatherPreset[key]||key]))},k.sky||'')));
    const base={},args={};
    for(let j=0;j<=i;j++){
      const current=selected[j],preset=skies[current.sky]||{};
      Object.assign(base,preset,j<i?current:{});
      Object.assign(args,preset.args,j<i?current.args:{});
    }
    const sliders=Object.entries(S.weatherFields).filter(([name])=>name!=='bars'||s.mode==='movie')
      .map(([name,[title,min,max,init]])=>label(title,value(name,k[name],min,max,base[name]??init),min+'…'+max));
    body+='<div class="fields space">'+sliders.join('')+'</div>';
    if(s.filter==='polar-signal.wgsl'){
      body+=gap('<b>极夜失联</b><div class="fields space">'+Object.entries(frostParams).map(([name,title])=>
        label(title+' %',value('args.'+name,k.args?.[name],0,100,args[name]??0))).join('')+'</div>');
    }else if(s.filter||k.args){
      body+=gap(label('滤镜参数',input('shotArgs',JSON.stringify(k.args||{})),'JSON 对象，数值 0–100'));
    }
    body+=gap(empty('留空会沿用预设或上一个关键帧的值。气温会把总降水量分配给雨和雪，−2°C 以下全雪，3°C 以上全雨。黑场为 −100，闪白为 100。'));
  }
  return block('分镜与环境',body);
}
function editKey(cmd,v,n){
  if(cmd==='keyPick'){
    const [kind,i]=v.split(':');focusKey={id,kind,index:Number(i)};draw();return;
  }
  const s=n.shot, end=S.shotLength(n);
  if(cmd==='fit'){
    const next=S.clone(s);
    if(!S.retimeShot(next,end)){flash('请给每个关键帧至少留一帧时间。');return}
    checkpoint();n.shot=next;draw();return;
  }
  const keys=s[v]||[], index=focusKey.index;
  if(cmd==='keyRemove'){
    checkpoint();keys.splice(index,1);
    if(keys.length)keys[0].at=0;else delete s[v];
    focusKey.index=Math.max(0,index-1);
  }else{
    let after=focusKey.kind===v?index:keys.length-1;
    const gap=i=>(keys[i+1]?.at??end)-keys[i].at;
    if(keys.length){
      if(keys.length>=64)return;
      if(gap(after)<2)after=keys.findIndex((k,i)=>gap(i)>=2);
      if(after<0&&keys.at(-1).at<end)after=keys.length-1;
      if(after<0){flash('当前时长已无空帧。');return}
    }else after=-1;
    const key=after<0?{at:0}:{at:keys[after+1]?keys[after].at+Math.floor(gap(after)/2):end};
    if(v==='camera')Object.assign(key,after<0?{waypoint:defaultPoint()}:{...keys[after],at:key.at});
    checkpoint();keys.splice(after+1,0,key);s[v]=keys;
    focusKey={id,kind:v,index:after+1};
  }
  draw();
}
function bindShot(n,key,v,raw,parsed){
  const s=n.shot;
  if(key==='shotMode'){
    if(v==='legacy'){
      const p=s.camera?.[0]?.waypoint;
      if(p!==undefined)n.camera={waypoint:p};
      delete n.shot;
    }else{
      const first=n.camera?.waypoint??defaultPoint();
      delete n.camera;
      const next=n.shot||{};next.mode=v;
      if(v==='movie'&&n.bubble){delete n.bubble;flash('切换到过场，已取消本节点的气泡触发。可撤销。')}
      if(v==='radio'){delete next.camera;delete next.keep}
      else if(!next.camera?.length)next.camera=[{at:0,waypoint:first}];
      if(v!=='movie')for(const k of next.weather||[])delete k.bars;
      n.shot=next;
    }
    focusKey.id=null;
  }else if(key==='shotArgs'){
    const k=s.weather[focusKey.index];
    if(Object.keys(parsed).length)k.args=parsed;else delete k.args;
  }else{
    const parts=key.split('.').slice(2), field=parts.pop();
    let dest=s;
    for(const p of parts)dest=(dest[p]??={});
    if((raw===''&&field!=='at')||(field==='subject'&&v==='0'))delete dest[field];
    else dest[field]=['waypoint','subject'].includes(field)?Number(v):v;
    if(parts.at(-1)==='args'&&!Object.keys(dest).length)delete s.weather[focusKey.index].args;
  }
}
function camera(n){
  if(n.shot)return keyEditor(n);
  const c=n.camera;
  return block('镜头调度',shotMode(n)+gap(tick('camera',!!c,'进入此节点时移动镜头'))+(c?gap(grid(
    label('地图路径点',wpSelect('n.camera.waypoint',c.waypoint)),
    label('移动方式',pick('cameraMode',{'jump':'直接切换',0:'平移 0',1:'平移 1',2:'平移 2',3:'平移 3',4:'平移 4'},c.speed??'jump')))):''));
}
function options(n){
  let options=n.options.map((o,i)=>'<div class="option"><div class="spread"><strong>选项 '+num(i+1)+'</strong>'+(n.options.length>2?nav('removeOption','移除','quiet danger',i):'')+'</div>'+
    grid(textField('按钮文字','n.options.'+i+'.text',o.text,n.options.length===2?10:7),go('选择后转到','n.options.'+i+'.to',o.to))+'</div>').join('');
  const timer=tick('timed',n.frames!==undefined,'限时决定')+(n.frames!==undefined?gap(grid(duration(n,'可选帧数'),label('超时自动选择',pick('n.default',Object.fromEntries(n.options.map((o,i)=>[i+1,o.text])),n.default)))):'');
  return block('选择去向',options+(n.options.length<3?nav('addOption','＋ 添加第三项'):'')+gap(timer));
}
function eventForm(n){
  const k=n.name;
  let body=label('事件',pick('cue',{'custom':'自定义事件',...S.cueNames},S.own(S.cueNames,k)?k:'custom'));
  if(!S.own(S.cueNames,k))body+=gap(label('事件名',input('n.name',k)));
  if(k==='objective'){
    const d=n.data||{};
    body+=gap(grid(label('目标',pick('n.data.id',Object.fromEntries(g().goals.map(g=>[g.id,g.title])),d.id)),label('操作',pick('n.data.op',{start:'开始',restart:'重启',set:'设定进度',add:'增加进度',done:'完成',failed:'失败',hide:'隐藏'},d.op))));
    if(['set','add'].includes(d.op))body+=gap(label('数值',input('n.data.value',d.value??0,'number')));
  }else{
    body+=gap(empty('事件会交给关卡的 Lua 脚本处理。跳读时也会触发。'));
    if(!S.own(S.cueNames,k)||n.data)body+=gap(label('附加数据','<textarea data-bind="cueData">'+esc(JSON.stringify(n.data||{},null,2))+'</textarea>','JSON'));
  }
  return block('演出事件',body+trigger(n));
}
function nodeForm(n){
  const index=h().nodes.indexOf(n);
  let b=heading(S.kinds[n.op],kindTag(n.op)+'　'+num(index+1)+' / '+num(h().nodes.length)+'　'+esc(n.id),
    nav('move','↑','small','-1','上移排序，不变更跳转')+nav('move','↓','small','1','下移排序，不变更跳转')+
    nav('rename','编号')+nav('copy','复制')+nav('remove','删除','small danger'));
  if(n.op==='line'||n.op==='choice'){
    b+=block('',(n.op==='line'?grid(speaker(n),duration(n,'自动播放时长')):speaker(n))+
      gap(textField(n.op==='line'?'对白':'提问','n.text',n.text,60,3))+gap(voice(n))+trigger(n)+
      (n.op==='line'?gap(tick('n.required',n.required,'必读，跳读在此停下')):''));
    if(n.op==='choice')b+=options(n);
  }else if(n.op==='card'){
    b+=block('',textField('时间与地点','n.caption',n.caption,18)+gap(textField('标题','n.title',n.title,14))+
      gap(textField('说明','n.text',n.text,23,2))+gap(grid(duration(n),tick('n.required',n.required,'必须播完'))));
  }else if(n.op==='set'||n.op==='branch'){
    b+=block(n.op==='set'?'写入整数':'判断相等',grid(label('变量名',input('n.var',n.var)),label('数值',input('n.value',n.value,'number')))+gap(empty('未声明的变量按 0 读取。')));
  }else if(n.op==='cue')b+=eventForm(n);
  else if(n.op==='await'){
    b+=block('等待游戏事件',label('信号名',input('n.signal',n.signal))+gap(tick('timed',n.frames!==undefined,'超时后另走一条剧情线'))+
      (n.frames!==undefined?gap(grid(duration(n),go('超时后转到','n.timeout',n.timeout))):'')+
      gap(empty('等待期间战斗继续。由关卡调用 radio.signal 唤醒。')));
  }else if(n.op==='pause'){
    b+=block('暂停剧情推进',grid(duration(n),tick('n.required',n.required,'不可跳过'))+gap(empty('只等待剧本时间，不暂停战场。'))+trigger(n));
  }else b+=block('片段结束',empty('继续播放队列里的下一段。战役胜负由关卡事件决定。'));
  if(['line','choice','card'].includes(n.op))b+=camera(n);
  if(!['end','choice'].includes(n.op))b+=block('后续剧情',n.op==='branch'?
    grid(go('相等','n.next',n.next),go('不相等','n.otherwise',n.otherwise)):go(n.op==='await'?'收到信号后转到':'下一节点','n.next',n.next));
  return b;
}

function actorForm(c) {
  const w=portrait(c);
  const files=Array.from(avail).filter(f=>S.file(f)&&/\.png$/i.test(f)).sort();
  return heading('通讯角色','CAST　/　'+esc(id),nav('remove','删除','small danger'))+
    block('角色资料',grid(textField('姓名','c.name',c.name,6),label('强调色',input('c.color',c.color||'#8AE8D9','color')))+
      gap(textField('职务与呼号','c.role',c.role,16))+gap(label('头像',pick('portrait',{'':'使用文字呼号',...Object.fromEntries(files.map(f=>[f,f]))},w||''))))+
    block('本地资源',empty('把方形 PNG 和语音 WAV 放到工程根目录，再打开工程即可使用。头像自动加入通讯面板。建议使用 256 到 1024 像素的方形图片。'));
}
const phrases=()=>h().bubbles||[];
const bubble=key=>phrases().find(b=>b.id===key);
const subjects=()=>project.flow.plugin==='ice.beacon'?
  {1:'1 · 第二辆运输车',2:'2 · 北门哨兵',3:'3 · 救援车',4:'4 · 待绑定'}:
  {1:'槽位 1',2:'槽位 2',3:'槽位 3',4:'槽位 4'};
function trigger(n){
  if(n.shot?.mode==='movie'&&!n.bubble)return '';
  const links=Object.fromEntries(phrases().map(b=>[b.id,(b.speaker||b.id)+' · '+b.text]));
  const link=pick('n.bubble',{'':'不触发',...links},n.bubble||'');
  return gap(label('战场气泡','<div class="inline">'+link+nav('phrase',n.bubble?'编辑':'气泡库','small',n.bubble||'')+'</div>','到达时触发，跳过时略过'));
}
function bubbleForm(b){
  if(!b)return heading('战场气泡','FIELD')+block('添加一句短对白',empty('让战场上的单位或地图位置说话。可以由对白、选择或战斗事件触发，战斗照常进行。')+gap(nav('add','＋ 新建气泡','primary')));
  const fixed=b.subject===undefined;
  return heading('战场气泡','FIELD　/　'+esc(id),nav('remove','删除','small danger'))+
    block('对白',grid(textField('发言人（可留空）','b.speaker',b.speaker,10),label('强调色',input('b.color',b.color||'#6CEADC','color')))+
      gap(textField('气泡正文','b.text',b.text,48,2))+
      gap(grid(label('停留帧数',input('b.frames',b.frames??100,'number','min="1" max="5400"'),seconds(b.frames??100)),
        label('上移像素',input('b.lift',b.lift||0,'number','min="0" max="180"')))))+
    block('发言位置',grid(label('跟随方式',pick('bubbleAnchor',{actor:'跟随单位',point:'固定路径点'},fixed?'point':'actor')),
      fixed?label('地图路径点',wpSelect('b.waypoint',b.waypoint)):label('单位槽位',pick('b.subject',subjects(),b.subject)))+
      gap(empty(fixed?'路径点在迷雾中或屏幕外时，气泡会隐藏。':'使用镜头的单位槽。发言时记住该单位，未绑定时跳过。在迷雾中或屏幕外时隐藏。')))+
    block('触发方式',empty('从剧本的对白、选择、事件或等待节点选取本条气泡，也可在关卡脚本中调用。无需等待电台播完。')+
      (!fixed?gap('<code>radio.subject{slot='+esc(b.subject)+', unit=unitId}</code>'):'')+
      gap('<code>radio.bubble("'+esc(id)+'")</code>'));
}
function pinForm(d){
  const p=d.marker, color=d.kind==='main'?'#84DEE4':'#FFCC85';
  return block('战场标记',tick('pin',!!p,'目标进行中显示标记')+
    (p?gap(grid(label('图标',pick('g.marker.icon',S.markerIcons,p.icon||'move')),
          label('强调色',input('g.marker.color',p.color||color,'color'))))+
        gap(grid(textField('简称','g.marker.text',p.text??d.title,p.progress?5:14),
          label('上移像素',input('g.marker.lift',p.lift||0,'number','min="0" max="180"'))))+
        gap(tick('g.marker.edge',p.edge!==false,'离开屏幕后在边缘指引方向'))+
        (d.max?gap(tick('g.marker.progress',p.progress,'在标记上显示进度或倒计时')):'')+
        gap(empty('默认指向定位路径点。用脚本绑定移动目标，传入 0 可恢复固定位置。'))+
        gap('<code>goals.track{id="'+esc(id)+'", unit=unitId}</code>'):''));
}
function goalForm(d){
  const kind=d.timer?'timer':d.max?'count':'simple';
  const waypoint=d.waypoint;
  const pointsHere=Object.keys(points);
  return heading('任务目标','GOAL　/　'+esc(id),nav('move','↑','small','-1','上移')+nav('move','↓','small','1','下移')+nav('remove','删除','small danger'))+
    block('目标栏',grid(textField('任务名','g.title',d.title,9),label('分类',pick('g.kind',{main:'主线',side:'支线'},d.kind)))+
      gap(textField('鼠标提示','g.hint',d.hint||'',14)))+
    block('战场定位',tick('goalCamera',waypoint!==undefined,'点击主线或支线标签时切换镜头')+
      (waypoint===undefined?'':gap(label('定位到地图路径点',pointsHere.length?
        pick('g.waypoint',Object.fromEntries(Array.from(new Set([...pointsHere,String(waypoint)]),i=>[i,shotTitle(i)])),waypoint):
        input('g.waypoint',waypoint,'number','min="0"')))))+
    pinForm(d)+
    block('进度与结算',grid(label('显示方式',pick('goalMode',{simple:'状态',count:'数值进度',timer:'倒计时'},kind)),
      d.max!==undefined?label(d.timer?'持续秒数':'目标值',input('g.max',d.max,'number','min="1"')):'')+
      (kind==='timer'?gap(tick('g.failOnTimeout',!!d.failOnTimeout,'时间到后判定失败')):kind==='count'?gap(tick('g.manual',!!d.manual,'达标后等待脚本确认')):'')+
      gap(empty('可用“事件 → 更新目标”开始、重置或完成此目标。计时与胜负跟随游戏逻辑帧。')))+
    block('脚本调用', '<code>goals.change{ id="'+esc(id)+'", op="start" }</code>');
}
function metaForm(){
  if(id==='flags'){
    return heading('初始变量','STORY　/　FLAGS',nav('newFlag','＋ 添加变量'))+
      block('整数状态',Object.entries(h().flags||{}).map(([k,v])=>'<div class="inline option">'+
        label(k,input('flag:'+esc(k),v,'number'))+nav('dropFlag','移除','small danger',k)+'</div>').join('')+empty('条件节点比较整数是否相等。没有初始值时从 0 开始。'));
  }
  if(id==='timing')return heading('演出与时间','STORY　/　TIME')+block('剧本起点',go('第一节点','h.start',h().start)+gap(tick('h.auto',!!h().auto,'开启自动继续')))+
    block('时间基准',grid(label('逐字间隔（毫秒）',input('h.typingMs',h().typingMs??40,'number','min="0" max="150"')),
      label('逻辑帧时长（毫秒）',input('frameMs',h().frameMs??32,'number','min="1" max="1000"')))+gap(empty('逐字间隔为 0 时直接显示整句。默认工坊速度约为每帧 32 毫秒。此处用于换算读秒，游戏速度由启动参数决定。')))+
    block('目标栏',textField('标题','gh.title',g().title||'行动目标',12));
  return heading('战役资料','CAMPAIGN　/　'+esc(project.flow.id))+block('战役菜单',label('战役名称',input('flow.title',project.flow.title))+gap(label('简介','<textarea data-bind="flow.subtitle">'+esc(project.flow.subtitle)+'</textarea>')))+
    block('第一关',label('关卡名称',input('level.title',map().title))+gap(label('目标',input('level.objective',map().objective)))+
      gap(label('简报','<textarea rows="4" data-bind="level.briefing">'+esc(map().briefing)+'</textarea>'))+gap(empty('地图  '+map().map)));
}
function form(){
  const c=tab==='nodes'?node(id):tab==='cast'?h().cast[id]:tab==='bubbles'?bubble(id):tab==='goals'?g().goals.find(x=>x.id===id):null;
  if(tab!=='meta'&&tab!=='bubbles'&&!c){id=first();if(id&&tab!=='nodes')return form();id=h().nodes[0].id;tab='nodes'}
  let context='';
  if(project.flow.stages.length>1&&['nodes','bubbles','goals'].includes(tab)){
    const where=S.stageUsers(project)[tab].get(id);
    const stages=where?Array.from(where):project.flow.stages;
    const current=stages.find(v=>v.id===lastStage)||stages[0];
    mapContext=current.map;points=maps[mapContext]||{};
    const choices=Object.fromEntries(stages.map(v=>[v.id,v.title+' · '+v.map]));
    context=label('路径点参考地图','<select id="mapContext">'+opts(choices,current.id)+'</select>',where?'关联 '+stages.length+' 关':'外部调用');
  }
  $('inspector').innerHTML='<div class="body">'+context+(tab==='nodes'?nodeForm(node(id)):tab==='cast'?actorForm(c):tab==='bubbles'?bubbleForm(c):tab==='goals'?goalForm(c):metaForm())+'</div>';
}
function face(c) {
  const url=asset(portrait(c));
  if(!url)return '<div class="badge">'+esc(c?.name?.slice(0,1)||'◌')+'</div>';
  return '<img src="'+esc(url)+'" alt="'+esc(c?.name)+'">';
}
function actor(c,n) {
  const color=/^#[a-fA-F0-9]{6}$/.test(c?.color||'')?c.color:'#84ECE2';
  return '<div class="actor">'+face(c)+'<div><span class="mono">'+(n?.op==='choice'?'等待指令':'频道已连接')+
    '</span><h2 style="color:'+color+'">'+esc(c?.name||'未选角色')+'</h2><small>'+esc(c?.role)+'</small></div></div>';
}
function screen(n,playing=false) {
  let html='', buttons='';
  const follow=(v,s,cls='')=>nav(playing?'step':'goto',s,cls,v);
  if(['line','choice'].includes(n.op)) {
    const c=h().cast[n.who];
    html=actor(c,n)+'<div class="subtitle">'+esc(n.text)+'</div>';
    if(n.voice)buttons+=nav('play','▷ 试听','small',n.voice);
    if(n.op==='choice'){
      buttons+=n.options.map(o=>follow(o.to,o.text,'small primary')).join('');
    }else buttons+=follow(n.next,'继续  →','small primary');
  }else if(n.op==='card'){
    html='<div class="quietTitle">'+esc(n.caption)+'</div><h2 class="cardName">'+esc(n.title)+'</h2><div class="subtitle">'+esc(n.text)+'</div>';
    buttons+=follow(n.next,'继续  →','primary');
  }else{
    html='<div class="quietTitle">'+S.kinds[n.op]+'</div><div class="subtitle">'+esc(S.short(n))+'</div>';
    const names=n.op==='branch'?['相等','不相等']:n.op==='await'?['收到信号','已超时']:['下一步'];
    buttons+=S.targets(n).map((target,i)=>follow(target,names[i])).join('');
    if(n.op==='end')buttons+=nav(playing?'restart':'goto','从头开始','primary',h().start);
  }
  if(n.camera)html+='<div><small>镜头　'+esc(shotTitle(n.camera.waypoint))+'　'+(n.camera.speed===undefined?'直接切换':'平移 '+esc(n.camera.speed))+'</small></div>';
  if(n.frames&&n.op==='choice')html+='<small>限时 '+seconds(n.frames)+'　默认第 '+esc(n.default)+' 项</small>';
  return html+'<div class="monitorActions">'+buttons+'</div>';
}
function fieldPreview(b,d){
  if(!b&&!d?.marker)return '';
  const p=d?.marker, detail=b||p;
  const color=/^#[a-f0-9]{6}$/i.test(detail.color)?detail.color:(d?.kind==='side'?'#FFCC85':'#84DEE4');
  const t=d?.max||0;
  const progress=d?.timer?((t>=3600?Math.floor(t/3600)+':':'')+num(Math.floor(t/60)%60)+':'+num(t%60)):(t>999?'0%':'0/'+t);
  const icon={guard:'⬡',move:'◇',attack:'◎',radio:'◉',rescue:'✚',escort:'»'};
  const caption=b?(b.subject?subjects()[b.subject]:'路径点 '+b.waypoint)+'  ·  '+seconds(b.frames??100):S.markerIcons[p.icon||'move']+'  ·  路径点 '+d.waypoint;
  const content=b?((b.speaker?'<b><svg width="20" height="13" aria-hidden="true" viewBox="0 0 20 13"><path stroke="currentColor" stroke-width="2" d="M1 4v5m4-7v9m4-11v13m4-10v7m4-6v5"/></svg> '+esc(b.speaker)+'</b>':'')+esc(b.text)):
    '<i>'+esc(icon[p.icon||'move'])+'</i>'+esc(p.text??d.title)+(p.progress?' '+esc(progress):'');
  return '<div class="fieldDemo" style="--accent:'+color+'"><div class="'+(b?'speech':'pin')+'">'+content+
    '</div><span></span><small>'+esc(caption)+'</small></div>';
}
function preview() {
  const now=tab==='nodes'?node(id):tab==='cast'?h().nodes.find(n=>n.who===id):null;
  $('test').textContent=tab==='nodes'?'从此试读  ▷':'试读剧情  ▷';
  if(now)$('monitor').innerHTML=screen(now);
  else if(tab==='cast')$('monitor').innerHTML=actor(h().cast[id])+'<div class="subtitle">该角色尚无对白。</div>';
  else if(tab==='bubbles')$('monitor').innerHTML=fieldPreview(bubble(id))||'<div class="subtitle">创建气泡后可在这里预览。</div>';
  else if(tab==='goals'){
    const d=g().goals.find(x=>x.id===id);
    $('monitor').innerHTML='<div class="quietTitle">'+esc(g().title)+'</div><h2 class="cardName">'+esc(d.title)+'</h2>'+
      '<p class="subtitle">'+esc(d.hint)+'</p><small>'+(d.kind==='side'?'支线':'主线')+'　'+(d.timer?esc(d.max)+' 秒':d.max?'0 / '+esc(d.max):'进行中')+'</small>'+fieldPreview(null,d);
  }else $('monitor').innerHTML='<div class="quietTitle">'+esc(project.flow.title)+'</div><h2 class="cardName">'+esc(map().title)+'</h2><p class="subtitle">'+esc(map().objective)+'</p>';
  const pred=tab==='nodes'?h().nodes.filter(t=>S.targets(t).includes(id)):tab==='cast'?h().nodes.filter(t=>t.who===id):tab==='bubbles'&&id?h().nodes.filter(t=>t.bubble===id):tab==='goals'?h().nodes.filter(t=>t.name==='objective'&&t.data?.id===id):[];
  function link(n,tag){return '<button data-do="goto" data-v="'+esc(n.id)+'" class="trigger"><small>'+esc(tag)+'</small>'+kindTag(n.op)+'<b>'+esc(S.short(n))+'</b><i>→</i></button>'}
  let routes=[];
  if(now&&tab==='nodes')routes.push(...S.targets(now).map((v,i)=>node(v)?link(node(v),now.op==='choice'?'选择 '+(i+1):now.op==='branch'?['相等','其他'][i]:i?'超时':'转到'):''));
  $('links').innerHTML='<h2>'+(tab==='nodes'?'剧情连接':'关联节点')+'</h2>'+routes.join('')+pred.map(t=>link(t,tab==='nodes'?'来自':'引用')).join('')+
    (!pred.length&&!routes.length?empty(tab==='bubbles'?'可由关卡脚本独立触发。':tab==='goals'?'目标还可以由关卡脚本直接触发。':'暂无关联节点'):'')+
    (tab==='nodes'&&now?.id!==h().start?gap(nav('goto','↖ 返回剧本起点','quiet',h().start)):'');
}
function problems(){
  issues=S.lint(project,avail,{durations,points:maps[map().map]||{},maps,scripted:boot.inspection?.scripted,entries:boot.inspection?.entries});
  const errors=issues.filter(e=>!e.warn).length;
  $('review').innerHTML='<h2>剧本检查</h2>'+(issues.length?issues.slice(0,4).map((e,i)=>nav('issue',e.message,'qa'+(e.warn?'':' bad'),i)).join('')+
    (issues.length>4?nav('check','查看全部 '+issues.length+' 条','quiet'):''):'<div class="solved">✓　当前剧本检查通过</div>')+
    gap(empty(errors?'请先修复错误再保存工程。':'试读仅预览文字、选项和变量。镜头、战斗和最终结算请在 Oreo 中核对。'));
  for(const e of document.querySelectorAll('[data-count]')){
    const s=document.querySelector('[data-bind="'+e.dataset.count+'"]');
    if(!s)continue;
    e.textContent=S.len(s.value)+' / '+e.dataset.max;
    e.classList.toggle('counterWarn',S.len(s.value)>Number(e.dataset.max));
  }
}
function draw(reset=false) {
  mapContext=map().map;
  points=maps[mapContext]||{};
  const old=$('inspector').scrollTop;
  sidebar();form();problems();entries();preview();status();
  $('inspector').scrollTop=reset?0:old;
  if(reset)document.querySelector('.entry.sel')?.scrollIntoView({block:'nearest'});
}
function setPortrait(c,file){
  let w=project.layout.find(x=>x.id===c.portrait&&x.kind==='image');
  if(!file){
    if(w)project.layout.splice(project.layout.indexOf(w),1);
    delete c.portrait;return;
  }
  if(!w){
    c.portrait=S.unique(project.layout.map(x=>x.id),'face');
    w={id:c.portrait,kind:'image',anchor:'bottom',x:-289,y:30,w:164,h:164,hidden:true};
    project.layout.push(w);
  }
  w.image=file;
}
function bind(e) {
  const el=e.target, k=el.dataset.bind;
  if(el.id==='mapContext'){
    if(e.type==='change'){lastStage=el.value;draw()}
    return;
  }
  if(!k||locked)return;
  const instant=el.type==='checkbox'||el.tagName==='SELECT';
  const jsonField=k==='cueData'||k==='shotArgs';
  if(e.type==='change'&&k==='n.shot.filter'){
    typingGroup=null;
    // Change the filter controls without discarding the current key.
    draw();
    return;
  }
  if((e.type==='input'&&instant)||(e.type==='change'&&!instant&&!jsonField)){
    if(e.type==='change')typingGroup=null;
    return;
  }
  if(jsonField&&e.type==='input')return;
  const v=el.type==='checkbox'?el.checked:el.type==='number'?Number(el.value):el.value;
  if(k==='n.frames'||k==='b.frames')el.closest('.field').querySelector('small').textContent='约 '+seconds(v);
  let data;
  if(jsonField){
    try{data=JSON.parse(v);if(!data||Array.isArray(data)||typeof data!=='object')throw Error()}
    catch{flash('请输入有效的 JSON 对象');el.setCustomValidity('请输入 JSON 对象');el.reportValidity();return}
    el.setCustomValidity('');
  }
  checkpoint(instant?null:k);
  const n=node(id), d=g().goals.find(x=>x.id===id);
  if(k==='shotMode'||k==='shotArgs'||k.startsWith('n.shot.')){
    bindShot(n,k,v,el.value,data);
    if(k.endsWith('.at')){
      const marker=document.querySelector('.stamp.current');
      if(marker){marker.textContent=v;marker.title=seconds(v)}
    }
    const hint=el.closest('.field')?.querySelector('small');
    if(hint&&(k.endsWith('.at')||k==='n.shot.frames'))hint.textContent=seconds(k.endsWith('.at')?v:S.shotLength(n));
  }else if(k==='camera'){
    if(v)n.camera={waypoint:Number(Object.keys(points)[0]||0)};else delete n.camera;
  }else if(k==='cameraMode'){if(v==='jump')delete n.camera.speed;else n.camera.speed=Number(v)}
  else if(k==='timed'){
    if(v){n.frames=375;if(n.op==='choice')n.default=1;else n.timeout=n.next}
    else{delete n.frames;delete n.default;delete n.timeout}
  }else if(k==='cue'){
    n.name=v==='custom'?'event':v;delete n.data;
    if(v==='objective')n.data={id:g().goals[0].id,op:'start'};
  }else if(k==='cueData')n.data=data;
  else if(k==='n.data.op'){
    n.data.op=v;
    if(['set','add'].includes(v))n.data.value=1;else delete n.data.value;
  }else if(k==='goalCamera'){
    if(v)d.waypoint=defaultPoint();else{delete d.waypoint;delete d.marker}
  }else if(k==='n.bubble'){
    if(v)n.bubble=v;else delete n.bubble;
  }else if(k==='bubbleAnchor'){
    const b=bubble(id);
    if(v==='point'){delete b.subject;b.waypoint=defaultPoint()}
    else{delete b.waypoint;b.subject=1}
  }else if(k==='b.speaker'&&!v){
    delete bubble(id).speaker;
  }else if(k==='pin'){
    if(v){
      d.waypoint??=defaultPoint();
      d.marker={icon:'move',text:d.title,edge:true};
    }else delete d.marker;
  }else if(k==='goalMode'){
    delete d.timer;delete d.manual;delete d.failOnTimeout;delete d.max;
    if(v==='timer'){d.max=30;d.timer=true}else if(v==='count')d.max=3;
    else if(d.marker)delete d.marker.progress;
  }else if(k==='frameMs')h().frameMs=g().frameMs=v;
  else if(k==='portrait')setPortrait(h().cast[id],v);
  else if(k==='n.voice'){
    if(v){
      n.voice=v;project.radio.files||=[];
      if(!project.radio.files.includes(v))project.radio.files.push(v);
    }else delete n.voice;
  }else if(k.startsWith('flag:'))h().flags[k.slice(5)]=v;
  else{
    const parts=k.split('.'), key=parts.pop();
    let dest={n,c:h().cast[id],b:bubble(id),g:d,h:h(),gh:g(),flow:project.flow,level:map()};
    for(const p of parts)dest=dest[p];
    dest[key]=['n.default','n.camera.waypoint','g.waypoint','b.waypoint','b.subject'].includes(k)?Number(v):v;
  }
  stopAudio();
  if(instant)draw();
  else {problems();entries();preview();status()}
}

function modal(title,body,buttons='') {
  $('dialogBody').innerHTML='<div class="modal"><div class="spread"><h2>'+esc(title)+'</h2>'+nav('close','关闭','quiet')+'</div>'+body+(buttons?'<div class="actions">'+buttons+'</div>':'')+'</div>';
  if(!$('sheet').open)$('sheet').showModal();
}
function close(){if($('sheet').open)$('sheet').close()}
function exportJSON(name,data){
  const a=document.createElement('a'),url=URL.createObjectURL(new Blob([S.tactics.documentJSON(data)],{type:'application/json;charset=utf-8'}));
  a.href=url;a.download=name;document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),15000);
}
function filesDialog(){
  modal('导入与导出','<p>工程副本保存对白、任务、头像布局、战场编排和关卡资料。地图、Lua 脚本、图像和配音仍保存在原文件夹。</p>'+
    '<div class="actions">'+nav('load','导入 JSON')+nav('export','导出完整副本','primary')+'</div>'+
    '<p>也可单独导出要替换的文件。请按下面的相对路径放回工程。</p>'+
    Object.entries(S.paths).filter(([k])=>S.own(project,k)).map(([k,p])=>'<div class="spread"><code>'+esc(p)+'</code>'+nav('one','导出','small',k)+'</div>').join(''));
}
async function readFile(f){
  if(f.size>4*1024*1024)throw Error('文件过大 '+f.name);
  return (await f.text()).replace(/^\uFEFF/,'');
}
async function handle(dir,path) {
  const items=path.split('/'), leaf=items.pop();
  for(const part of items)dir=await dir.getDirectoryHandle(part);
  return dir.getFileHandle(leaf);
}
async function wavDuration(f){
  if(f.size<44||f.size>4*1024*1024)return 0;
  const data=new DataView(await f.arrayBuffer());
  const tag=i=>String.fromCharCode(...[0,1,2,3].map(k=>data.getUint8(i+k)));
  if(tag(0)!=='RIFF'||tag(8)!=='WAVE')return 0;
  let rate=0,channels=0,pcm=0;
  for(let i=12;i+8<=data.byteLength;){
    const k=tag(i),size=data.getUint32(i+4,true),start=i+8;
    if(start+size>data.byteLength)return 0;
    if(k==='fmt '){
      if(size<16||data.getUint16(start,true)!==1||data.getUint16(start+14,true)!==16)return 0;
      channels=data.getUint16(start+2,true);rate=data.getUint32(start+4,true);
    }else if(k==='data')pcm=size;
    i=start+size+size%2;
  }
  if(![1,2].includes(channels)||rate<8000||rate>48000||!pcm||pcm%(2*channels))return 0;
  const seconds=pcm/(2*channels*rate);
  return seconds<=30?seconds:0;
}
async function readProject(dir,files) {
  const raw={}, object={}, media=[];
  for(const [k,p] of Object.entries(S.paths)){
    let f;
    try{f=dir?await (await handle(dir,p)).getFile():files.get(p)}
    catch(e){if(k==='tactics'&&e.name==='NotFoundError')continue;throw e}
    if(k==='tactics'&&!f)continue;
    if(!f)throw Error('缺少文件 '+p);
    raw[k]=await readFile(f);
    try{object[k]=JSON.parse(raw[k])}catch{throw Error('JSON 格式错误 '+p)}
  }
  S.structure(object);
  if(dir){
    for await(const item of dir.values())if(item.kind==='file'&&S.file(item.name)&&/\.(png|wav)$/i.test(item.name))media.push(await item.getFile());
  }else for(const [p,f] of files)if(S.file(p)&&/\.(png|wav)$/i.test(p))media.push(f);
  const durations={},maps={};
  for(const f of media)if(S.voice(f.name))durations[f.name]=await wavDuration(f);
  const stages=new Set(object.flow.stages.map(s=>s.map));
  // Include loose project maps for authors adding a chapter. Read only map
  // metadata and never evaluate INI text or write anything under Maps.
  const include=name=>{
    if(stages.size<128&&S.file(name)&&/\.(map|mpr|yrm)$/i.test(name))stages.add('project/'+name);
  };
  if(dir){
    try{
      const levels=await dir.getDirectoryHandle('Maps');
      for await(const item of levels.values())if(item.kind==='file')include(item.name);
    }catch(e){if(e.name!=='NotFoundError')throw e}
  }else for(const key of files.keys())if(key.startsWith('Maps/'))include(key.slice(5));
  for(const stage of stages){
    if(!stage?.startsWith('project/')||!S.file(stage.slice(8))||!/\.(map|mpr|yrm)$/i.test(stage))continue;
    const points={};
    const name='Maps/'+stage.slice(8);
    try{
      const f=dir?await (await handle(dir,name)).getFile():files.get(name);
      if(f)maps[stage]=points;
      if(f && f.size<16*1024*1024){
        const lines=(await f.text()).split(/\r?\n/);
        let section=false;
        for(const line of lines){
          if(/^\s*\[/.test(line))section=/^\s*\[Waypoints\]/i.test(line);
          const m=section&&line.match(/^\s*(\d+)\s*=\s*(\d+)/);
          if(m)points[m[1]]=[Number(m[2])%1000,Math.floor(Number(m[2])/1000)];
        }
      }
    }catch(e){if(e.name!=='NotFoundError')throw e}
  }
  return {dir,raw,object,media,durations,maps,points:maps[object.flow.stages[0].map]||{}};
}
function install(res,keep=false){
  stopAudio();
  for(const url of urls.values())URL.revokeObjectURL(url);
  urls.clear();
  for(const f of res.media)urls.set(f.name,URL.createObjectURL(f));
  avail=new Set(urls.keys());root=res.dir;rawSource=res.raw;src='';
  durations=res.durations;points=res.points;maps=res.maps;
  if(!keep)lastStage='';
  baseline=S.clone(res.object);clean=JSON.stringify(baseline);
  if(!keep){
    project=res.object;undo=[];redo=[];filter='';tab='nodes';
    id=h().nodes.find(n=>n.op==='line')?.id||h().start;
  }
  draw(true);
}
async function chooseRoot(){
  try{return await window.showDirectoryPicker({id:'oreo-story-project',mode:'readwrite'})}
  catch(e){if(e.name==='AbortError')return null;throw e}
}
async function openProject(){
  if(changed()&&!confirm('放弃当前未保存的改动并打开另一个工程？'))return;
  if(!window.showDirectoryPicker){$('folder').click();return}
  const dir=await chooseRoot();
  if(dir){install(await readProject(dir));flash('已打开 '+dir.name)}
}
$('folder').onchange=async function(){
  try{
    if(!this.files.length)return;
    const map=new Map(Array.from(this.files,f=>[f.webkitRelativePath.split('/').slice(1).join('/'),f]));
    install(await readProject(null,map));
    flash('当前浏览器已用只读方式打开，请使用导出。');
  }catch(e){flash(e.message)}finally{this.value=''}
};
$('jsonFile').onchange=async function(){
  try{
    if(!this.files.length)return;
    const data=JSON.parse(await readFile(this.files[0]));
    const q=S.clone(project);
    if(data?.format==='oreo-story-1')Object.assign(q,Object.fromEntries(Object.keys(S.paths).filter(k=>k!=='tactics'||S.own(data.project,k)).map(k=>[k,data.project[k]])));
    else if(data?.hud?.sheets)q.tactics=data;
    else if(data?.hud?.nodes)q.radio=data;
    else if(data?.hud?.goals)q.goals=data;
    else if(Array.isArray(data))q.layout=data;
    else if(data?.stages)q.flow=data;
    else throw Error('没有找到可导入的剧本资料');
    if(q.tactics&&!baseline.tactics)throw Error('请先在工程安装 story.tactics 插件。');
    S.structure(q);S.lint(q,avail);
    checkpoint();project=q;goTab('nodes');flash('已导入，保存前仍可撤销。');
  }catch(e){flash(e.message)}finally{this.value=''}
};
async function writeFile(file,data){
  const w=await file.createWritable();
  try{await w.write(data);await w.close()}catch(e){try{await w.abort()}catch{}throw e}
}
async function save(){
  if(boot.inspection){
    exportJSON('chapter-preview.'+boot.inspection.stage+'.json',{format:'oreo-chapter-preview-1',project});
    flash('已导出单关试读副本，不含 Lua、关卡解锁与正式进度。');return;
  }
  if(!changed()){flash('还没有需要写入的修改。');return}
  if(!root&&!window.showDirectoryPicker){filesDialog();return}
  // User chooses the project. Refuse stale writes, including if an external
  // editor changed files between selection and the start of this save.
  if(!root){
    const dir=await chooseRoot();
    if(!dir)return;
    const read=await readProject(dir);
    if(!eq(read.object,baseline))throw Error('所选工程与当前底稿不同。请先导出副本，打开目标工程后再导入。');
    install(read,true);
  }
  if(issues.some(e=>!e.warn)){showIssues();return}
  const writes=[];
  for(const [k,p]of Object.entries(S.paths)){
    if(eq(project[k],baseline[k]))continue;
    const dest=await handle(root,p), current=await readFile(await dest.getFile());
    if(current!==rawSource[k])throw Error('外部文件已更新，未覆盖 '+p+'。请先导出副本，再打开工程。');
    writes.push({k,dest,current,next:S.tactics.documentJSON(project[k])});
  }
  if(!writes.length){flash('没有变化');return}
  const done=[];
  try{
    for(const x of writes){
      if(await readFile(await x.dest.getFile())!==x.current)throw Error('文件已在其他编辑器中变更');
      await writeFile(x.dest,x.next);
      done.push(x);
      if(await readFile(await x.dest.getFile())!==x.next)throw Error('写入校验未通过');
    }
  }catch(e){
    let incomplete=false;
    for(const x of done.reverse()){
      try{
        if(await readFile(await x.dest.getFile())===x.next)await writeFile(x.dest,x.current);
        else incomplete=true;
      }catch{incomplete=true}
    }
    throw Error('保存失败，'+(incomplete?'请核对磁盘内容。':'已取消本次写入。')+' '+e.message);
  }
  for(const x of done)rawSource[x.k]=x.next;
  clean=JSON.stringify(project);baseline=S.clone(project);
  flash('已写回并复读 '+writes.length+' 个文件。可在排练台查看改动，发布前请重新导出。');
}

function showIssues(){
  modal('检查剧本',issues.length?issues.map((x,i)=>nav('issue',(x.warn?'提示　':'错误　')+x.id+'　'+x.message,'qa'+(x.warn?'':' bad'),i)).join(''):
    '<div class="solved">未发现缺失的连接、头像或配音引用。</div><p>仍需用实际地图检查脚本事件、镜头位置、过关条件和可操作空间。</p>');
}
function help(){
  modal('使用剧情工坊','<p><b>一　打开工程</b><br>选择 Mods 内的 Storywatch 文件夹。请保留文件夹里的脚本、地图和资源。首次打开内置样例时可以直接试改。</p>'+
    '<p><b>二　连接剧情</b><br>选择左侧节点，修改对白、下一节点或条件。“插入”会接在有唯一下一节点的当前条目后面。移动上下顺序只改变列表。在「气泡」创建战场短句，回到对白、选择、事件或等待节点选取。任务里的「战场标记」可为目标开启图标、进度和屏外指引。</p>'+
    '<p><b>三　战场编排</b><br>从关卡设置复制后续关卡，指定解锁条件与开场节点。标绘中点地图路径点画路线。演员绑定单位后，在动作中排队形、在事件中配触发条件与气泡。先处理红色检查提示，再保存工程。</p>'+
    '<p><b>四　试读和保存</b><br>试读时直接点选路径。等待信号时可以模拟成功或超时，不会改动游戏。撤销使用 Ctrl+Z，保存使用 Ctrl+S。配音只在点击试听时播放。</p>'+
    '<p><b>五　排练与发布</b><br>保存会写回源工程。在剧情排练台打开同一工程，可以自动重载、设置断点和重开场景。含 Story.json 的工程请从排练台预检并导出，这样才会组装分关对白和 Lua。旧战役包不会自动变化。</p><p class="note">本页离线运行。浏览器不支持目录写入时，可用“导入导出”逐一导出 JSON 文件。</p>');
}
function testing(key,reset=false) {
  if(reset||!test)test={flags:new Map(Object.entries(h().flags||{})),trace:[]};
  stopAudio();
  let n=node(key);
  for(let step=0;step<512&&n;step++){
    const log=s=>test.trace.push(n.id+'　'+s);
    if(n.op==='set'){test.flags.set(n.var,n.value);log(n.var+' = '+n.value)}
    else if(n.op==='cue'){log('事件　'+(S.cueNames[n.name]||n.name))}
    else if(n.op==='branch'){
      const current=test.flags.get(n.var)??0;
      log('判断　'+n.var+' = '+current);
      n=node(current===n.value?n.next:n.otherwise);continue;
    }else{
      log(S.short(n));test.at=n.id;
      const buttons=nav('goto','编辑当前节点','small',n.id)+nav('restart','从起点重读')+
        (n.op==='choice'&&n.frames?nav('step','模拟超时','small',n.options[n.default-1]?.to):'');
      modal('剧情试读','<div class="signal">'+screen(n,true)+'</div><p class="note">只按台词和变量推演，关卡事件写入记录。可手动模拟信号和变量。</p>'+
        '<div class="testing">'+esc(test.trace.slice(-8).join('\n'))+'</div>'+
        '<div class="inline"><input id="testKey" placeholder="变量名" aria-label="试读变量名" value="saved"><input id="testValue" type="number" aria-label="模拟值" value="1">'+nav('setTest','模拟写入')+'</div>',buttons);
      const tape=document.querySelector('.testing');tape.scrollTop=tape.scrollHeight;return;
    }
    n=node(n.next);
  }
  modal('试读暂停',empty('遇到断链或过多的连续事件。请返回剧本检查当前分支。'));
}
function add(duplicate=false){
  if(tab==='nodes'){
    if(h().nodes.length>=512){flash('单个剧本已达 512 个节点');return}
    checkpoint();const n=node(id);
    const fresh=S.insert(project,h().nodes.indexOf(n),duplicate?n.op:$('newKind').value,duplicate);
    if(!n.next)flash('已在列表插入，请手动连接选择或起始节点。');
    goTab('nodes',fresh.id);
  }else{
    const isCast=tab==='cast', isBubble=tab==='bubbles';
    const all=isCast?Object.keys(h().cast):(isBubble?phrases():g().goals).map(d=>d.id);
    if(all.length>=(isCast?12:isBubble?128:20)){flash('已达数量上限');return}
    const key=prompt('输入新的'+tabs[tab]+'编号，限英文、数字、点、短横线和下划线',S.unique(all,isCast?'actor':isBubble?'bubble':'goal'));
    if(key===null)return;
    if(!S.key(key)||all.includes(key)){flash('编号须以英文字母开头且唯一。');return}
    checkpoint();
    if(isCast)h().cast[key]={name:'新角色',role:'未指派',color:'#82E5D4'};
    else if(isBubble)(h().bubbles??=[]).push({id:key,text:'收到。',waypoint:defaultPoint(),color:'#84DEE4',frames:100,lift:12});
    else g().goals.push({id:key,title:'新目标',kind:'side',hint:''});
    goTab(tab,key);
  }
}
function remove(){
  if(['bubbles','goals'].includes(tab)){
    const ref=S.tactics.references(project,tab,id)[0];
    if(ref){flash('战场编排中的 '+ref.stage+' / '+ref.id+' 仍在使用，请先修改它。');return}
  }
  if(tab==='nodes'){
    if(h().nodes.length===1){flash('请保留一个节点');return}
    const choices=h().nodes.filter(n=>n.id!==id);
    modal('删除节点 '+id,'<p>所有指向本节点的剧情连接会转到下面指定的位置。外部脚本中的引用需要手动检查。</p>'+
      '<select aria-label="替代节点" id="redirect">'+choices.map(n=>option(n.id,n.id+' · '+S.short(n),node(id).next)).join('')+'</select>',
      nav('close','取消')+nav('acceptRemove','删除并重连','danger'));
  }else if(tab==='cast'){
    if(Object.keys(h().cast).length===1||h().nodes.some(n=>n.who===id)){flash('请先调整引用该角色的对白，并保留至少一位角色。');return}
    if(!confirm('从工程中移除此角色和头像控件？原图文件会保留。'))return;
    checkpoint();setPortrait(h().cast[id],'');delete h().cast[id];goTab(tab);
  }else if(tab==='bubbles'){
    if(h().nodes.some(n=>n.bubble===id)){flash('请先取消剧本节点对该气泡的引用。');return}
    if(!confirm('删除此气泡？关卡脚本中调用它的地方将不再显示这句对白。'))return;
    checkpoint();h().bubbles=phrases().filter(b=>b.id!==id);goTab(tab);
  }else if(tab==='goals'){
    if(g().goals.length===1||h().nodes.some(n=>n.name==='objective'&&n.data?.id===id)){flash('已有事件引用该目标或目标数量不足');return}
    if(project.flow.plugin==='ice.beacon' && S.station.goals.includes(id)){flash('十七站脚本会直接引用这个目标。请先修改关卡脚本。');return}
    if(!confirm('删除这个目标？请确认其他 Lua 脚本没有引用它。'))return;
    checkpoint();g().goals=g().goals.filter(n=>n.id!==id);goTab(tab);
  }
}
function action(cmd,v,e){
  const n=node(id);
  switch(cmd){
    case 'keyPick':case 'keyAdd':case 'keyRemove':case 'fit':editKey(cmd,v,n);break;
    case 'tab':goTab(v);break;
    case 'select':goTab(tab,v);break;
    case 'phrase':goTab('bubbles',v);break;
    case 'goto':if(node(v)){close();goTab('nodes',v)}break;
    case 'play':play(v,e);break;
    case 'sync':{
      if(n?.op==='line' && durations[n.voice]){
        checkpoint();
        n.frames=Math.ceil((durations[n.voice]*1000+400)/(h().frameMs||32));
        draw();flash('已在配音后预留 0.4 秒。');
      }
      break;
    }
    case 'step':testing(v);break;
    case 'restart':testing(h().start,true);break;
    case 'setTest':{
      const k=$('testKey').value,z=Number($('testValue').value);
      if(!S.key(k)||!S.int(z,-2147483647,2147483647)){alert('变量名或整数值不合法');return}
      test.flags.set(k,z);test.trace.push('模拟　'+k+' = '+z);
      const t=document.querySelector('.testing');t.textContent=test.trace.slice(-8).join('\n');t.scrollTop=t.scrollHeight;
      break;
    }
    case 'issue':{
      const hit=issues[Number(v)];close();
      if(hit.tab==='tactics'){battlefield(hit);break}
      goTab(hit.tab,hit.tab==='meta'?(['flags','flow'].includes(hit.id)?hit.id:'timing'):hit.id);break;
    }
    case 'check':showIssues();break;
    case 'close':close();break;
    case 'add':add();break;
    case 'copy':add(true);break;
    case 'rename':{
      const key=prompt('修改节点编号。工程里的剧情连接会自动更新，Lua 中的名称需要手动修改。',id);
      if(!key||id===key)break;
      if(!S.key(key)||node(key)){flash('请输入未使用的有效编号');break}
      checkpoint();S.rename(project,id,key);goTab('nodes',key);break;
    }
    case 'move':{
      const arr=tab==='goals'?g().goals:h().nodes;
      const a=arr.findIndex(n=>n.id===id),b=a+Number(v);
      if(b<0||b>=arr.length)break;
      checkpoint();[arr[a],arr[b]]=[arr[b],arr[a]];draw();break;
    }
    case 'addOption':checkpoint();n.options.push({text:'第三项',to:n.options[0].to});draw();break;
    case 'removeOption':{
      checkpoint();n.options.splice(+v,1);
      if(n.default)n.default=n.default===Number(v)+1?1:n.default>Number(v)+1?n.default-1:n.default;
      draw();break;
    }
    case 'remove':remove();break;
    case 'acceptRemove':checkpoint();id=S.remove(project,id,$('redirect').value);close();goTab('nodes',id);break;
    case 'newFlag':{
      const key=prompt('初始变量名');
      if(!key)break;
      if(!S.key(key)||S.own(h().flags||{},key)){flash('请输入唯一有效的变量名');break}
      checkpoint();h().flags||={};h().flags[key]=0;draw();break;
    }
    case 'dropFlag':checkpoint();delete h().flags[v];draw();break;
    case 'load':close();$('jsonFile').click();break;
    case 'export':exportJSON('story.source.json',{format:'oreo-story-1',project});break;
    case 'one':exportJSON(S.paths[v].split('/').at(-1),project[v]);break;
  }
}
async function guard(fn){
  if(locked)return;
  locked=true;document.querySelector('main').inert=true;status();
  try{await fn()}
  catch(e){if(e.name!=='AbortError')flash(e.name==='NotFoundError'?'工程不完整，请选择含有 Plugins 和 flow.json 的 Storywatch 文件夹。':e.message)}
  finally{locked=false;document.querySelector('main').inert=false;status()}
}
document.addEventListener('click',e=>{
  const b=e.target.closest('button[data-do]');if(!b||locked)return;
  typingGroup=null;
  try{action(b.dataset.do,b.dataset.v,b)}catch(e){flash(e.message)}
});
$('inspector').addEventListener('input',bind);
$('inspector').addEventListener('change',bind);
$('open').onclick=()=>guard(openProject);
$('more').onclick=filesDialog;
$('save').onclick=()=>guard(save);
$('undo').onclick=()=>restore(undo,redo);
$('redo').onclick=()=>restore(redo,undo);
$('help').onclick=boot.inspection?()=>flash('这是本关的试读副本，可看分支图、编排和台词。更改只保留在本页，不写回源工程。'):help;
$('check').onclick=showIssues;
function battlefield(hit){
  if(locked||!project.tactics)return;
  stopAudio();
  StoryBoard.open({
    project:()=>project,maps,hit,checkpoint,dirty:changed,lastStage,inspection:!!boot.inspection,scripted:!!boot.inspection?.scripted,
    remember:s=>{lastStage=s},
    refresh:()=>{points=maps[map().map]||{};problems();entries();status()},
    restore:redoing=>redoing?restore(redo,undo):restore(undo,redo),
    history:()=>[undo.length,redo.length],back:()=>draw(),go:goTab,save:()=>guard(save),
  });
}
$('battle').onclick=()=>battlefield();
$('graph').onclick=()=>{
  if(locked)return;
  stopAudio();
  StoryGraph.open(h(),tab==='nodes'?id:h().start,issues,key=>goTab('nodes',key));
};
$('test').onclick=()=>issues.some(e=>!e.warn)?showIssues():testing(tab==='nodes'?id:h().start,true);
$('sheet').addEventListener('close',()=>{test=null;stopAudio()});
document.addEventListener('keydown',e=>{
  if(locked||$('sheet').open||$('atlas').open||$('battleRoom').open||(!e.ctrlKey&&!e.metaKey))return;
  const k=e.key.toLowerCase();
  if(k==='s'){e.preventDefault();guard(save)}
  if(k==='z'||k==='y'){
    e.preventDefault();
    if(k==='y'||e.shiftKey)restore(redo,undo);else restore(undo,redo);
  }
});
window.addEventListener('beforeunload',e=>{if(changed()){e.preventDefault();e.returnValue=''}});
draw(true);
})();
