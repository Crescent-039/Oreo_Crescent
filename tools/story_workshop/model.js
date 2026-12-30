/* Data-only operations shared by the standalone workshop and its offline tests. */
const Story = (() => {
  'use strict';
  const tactics=typeof module!=='undefined'&&module.exports?require('./tactics.js'):StoryTactics;
  const kinds = {line:'对白',choice:'选择',card:'场景字幕',cue:'事件',set:'赋值',
    branch:'条件',pause:'等待',await:'等信号',end:'结束'};
  const cueNames = {light:'点灯引路',patrol:'静默护送',dispatch:'车队出发',rescue:'折返营救',
    reinforce:'加固北门',stand:'开始坚守',objective:'更新目标',victory:'战役胜利',defeat:'战役失败'};
  const paths = {radio:'Plugins/Radio/game.json',goals:'Plugins/Goals/game.json',
    layout:'Plugins/Radio/ui.json',flow:'flow.json',tactics:'Plugins/Tactics/game.json'};
  // External Lua uses these keys directly. Do not apply this contract to
  // other campaigns opened from the same instance of the editor.
  const markerIcons={move:'前往',guard:'防守',escort:'护送',rescue:'救援',attack:'攻击',radio:'通讯'};
  const station={goals:['reply','hold','convoy','doctor','snow'],pages:['contact','route','lost']};
  const clone = v => JSON.parse(JSON.stringify(v));
  const own = (o,k) => Object.prototype.hasOwnProperty.call(o,k);
  const object = v => v !== null && typeof v === 'object' && !Array.isArray(v);
  const key = s => typeof s==='string' && /^[A-Za-z][A-Za-z0-9_.-]{0,47}$/.test(s);
  const len = s => Array.from(s || '').length;
  const int = (v,a,b) => Number.isInteger(v) && v>=a && v<=b;
  const text = (s,n) => typeof s==='string' && !!s.trim() && !/[\r\n\t]/.test(s) && len(s)<=n;
  const file = s => typeof s==='string' && /^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,126}$/.test(s) && !s.includes('..');
  const voice = s => file(s) && s.length<=96 && /\.wav$/i.test(s);
  const unique = (all,stem='line') => {
    let i=1, name; const taken=new Set(all);
    do { name=stem+String(i++).padStart(2,'0'); } while(taken.has(name));
    return name;
  };
  const targets = n => {
    if(n.op==='end')return [];
    if(n.op==='choice')return (n.options||[]).map(o=>o.to);
    if(n.op==='branch')return [n.next,n.otherwise];
    if(n.op==='await'&&n.frames!==undefined)return [n.next,n.timeout];
    return [n.next];
  };
  function replaceTarget(model,id,to) {
    const h=model.radio.hud;
    if(h.start===id) h.start=to;
    for(const e of tactics.references(model,'nodes',id))e.o[e.prop]=to;
    for(const n of h.nodes){
      for(const k of ['next','otherwise','timeout'])if(n[k]===id)n[k]=to;
      if(n.op==='choice')for(const o of n.options)if(o.to===id)o.to=to;
    }
  }
  function rename(model,id,to) {
    const nodes=model.radio.hud.nodes, node=nodes.find(n=>n.id===id);
    if(!node||!key(to)||nodes.some(n=>n!==node && n.id===to))throw Error('节点编号须以英文字母开头，且不能重复');
    replaceTarget(model,id,to);
    node.id=to;
  }
  function insert(model,index,op,duplicate=false) {
    const h=model.radio.hud, list=h.nodes, parent=list[index];
    const id=unique(list.map(n=>n.id),op);
    const after=parent.next || list.find(n=>n.op==='end')?.id || h.start;
    const who=parent.who || Object.keys(h.cast)[0];
    const next=after===id?h.start:after;
    const defaults={
      line:{who,text:'新对白',frames:125,next},
      choice:{who,text:'等待你的指令',options:[{text:'第一项',to:next},{text:'第二项',to:next}]},
      card:{caption:'时间与地点',title:'场景标题',text:'场景说明',frames:125,next},
      cue:{name:'event',next}, set:{var:'flag',value:1,next},
      branch:{var:'flag',value:1,next,otherwise:next},
      pause:{frames:60,next},await:{signal:'ready',next},end:{}
    };
    if(!own(defaults,op)||list.length>=512)throw Error('无法添加此节点');
    const fresh=duplicate?{...clone(parent),id}:{id,op,...defaults[op]};
    if(parent.next)parent.next=id;
    list.splice(index+1,0,fresh);
    return fresh;
  }
  function remove(model,id,to) {
    const h=model.radio.hud, i=h.nodes.findIndex(n=>n.id===id);
    if(i<0||h.nodes.length<=1)throw Error('请至少保留一个节点');
    if(to===id||!h.nodes.some(n=>n.id===to))throw Error('请指定替代节点');
    replaceTarget(model,id,to);
    h.nodes.splice(i,1);
    return to;
  }
  const shotModes={movie:'电影演出',guide:'战场引导',radio:'无线电'};
  const curves={smooth:'平滑',linear:'匀速',in:'加速',out:'减速',cut:'切换'};
  const weatherFields={
    ambient:['环境光 %',0,200,100],tint:['冷暖色调',-100,100,0],
    fade:['黑场 / 闪白',-100,100,0],bars:['上下黑边 ‰',0,220,0],
    rain:['降雨密度 %',0,200,0],snow:['降雪密度 %',0,200,0],
    fog:['雾浓度 %',0,100,0],sand:['沙尘强度 %',0,100,0],
    storm:['雷暴强度 %',0,100,0],temperature:['气温 °C',-60,60,14],
    wind:['风向 °',-180,180,0],speed:['风速与雪速 %',0,300,100],
    size:['雪花大小 %',25,200,100],
    shake:['震动像素',0,32,0]
  };
  const shotLength=n=>n.shot?.frames??n.frames??90;
  const shotTracks=['camera','weather'];
  function shotIssues(n,skies={},points={}) {
    const s=n.shot, problems=new Set(), parameters=new Set();
    const check=v=>problems.add(v);
    const end=shotLength(n);
    if(!object(s))return ['分镜必须是对象'];
    if(!own(shotModes,s.mode)||!['card','line','choice'].includes(n.op))check('分镜只能放在场景字幕、对白或选择节点');
    if(n.op==='choice'&&s.mode==='movie')check('选择节点需要保留操作，请改用战场引导或无线电');
    if(n.camera)check('同一节点只使用一种镜头调度方式');
    if(Object.keys(s).some(k=>!['mode','keep','frames','filter',...shotTracks].includes(k)))check('存在未知分镜属性');
    if(!int(end,1,5400))check('分镜时长应在 1 到 5400 帧之间');
    if(s.keep!==undefined&&typeof s.keep!=='boolean')check('请明确是否保留镜头落点');
    if(s.filter!==undefined&&(!file(s.filter)||s.filter.length>96||!s.filter.endsWith('.wgsl')))
      check('滤镜请填写 RenderFilters 下的 .wgsl 文件名');
    if(s.mode==='radio'&&s.camera?.length)check('无线电模式不移动镜头');
    for(const kind of shotTracks){
      if(s[kind]===undefined)continue;
      const track=s[kind], label=kind==='camera'?'镜头':'环境';
      if(!Array.isArray(track)||!int(track.length,1,64)){check(label+'轨需要 1 到 64 个关键帧');continue}
      let last=-1;
      for(const [i,k] of track.entries()){
        if(!object(k)){check('关键帧格式错误');continue}
        if(!int(k.at,0,end)||(i===0&&k.at!==0)||k.at<=last)check(label+'轨应从第 0 帧递增，不能超过分镜时长');
        last=k.at;
        if(k.curve!==undefined&&!own(curves,k.curve))check(label+'轨过渡类型无效');
        if(kind==='camera'){
          if(!int(k.waypoint,0,2147483647)||(Object.keys(points).length&&!own(points,k.waypoint)))
            check('请检查分镜路径点 '+(k.waypoint??''));
          if(!int(k.zoom??100,50,400)||!int(k.x??0,-4096,4096)||!int(k.y??0,-4096,4096))
            check('镜头缩放应为 50–400%，偏移不超过 4096 像素');
          if(k.subject!==undefined&&!int(k.subject,1,4))check('跟随对象槽位必须为 1 到 4');
          if(k.playerZoom!==undefined&&typeof k.playerZoom!=='boolean')check('玩家缩放开关无效');
          if(Object.keys(k).some(v=>!['at','curve','waypoint','subject','x','y','zoom','playerZoom'].includes(v)))check('存在未知的镜头属性');
          continue;
        }
        if(k.sky!==undefined&&(!key(k.sky)||!own(skies,k.sky)))check('环境预设不存在');
        const weather={...(own(skies,k.sky)?skies[k.sky]:{}),...k};
        for(const [id,value] of Object.entries(weather)){
          if(['at','curve','sky','args'].includes(id))continue;
          if(!own(weatherFields,id)){check('存在未知环境参数 '+id);continue}
          const [name,min,max]=weatherFields[id];
          if(!int(value,min,max))check(name+' 应为 '+min+' 到 '+max+' 的整数');
        }
        if(s.mode!=='movie'&&weather.bars)check('只有电影演出能加黑边');
        if(weather.args!==undefined){
          if(!object(weather.args)){check('滤镜参数需要 JSON 对象');continue}
          for(const [name,v] of Object.entries(weather.args)){
            parameters.add(name);
            if(!s.filter||!key(name)||!int(v,0,100)||parameters.size>7)check('先选择滤镜，最多填写 7 个取值为 0 到 100 的具名参数');
          }
        }
      }
    }
    return [...problems];
  }
  // Preserve the relative timing when fitting a shot to a changed voice length.
  function retimeShot(s,frames) {
    if(!int(frames,1,5400)||shotTracks.some(k=>(s[k]?.length||0)>frames+1))return false;
    const last=Math.max(1,...shotTracks.map(k=>s[k]?.at(-1)?.at||0));
    for(const kind of shotTracks){
      const keys=s[kind]||[];
      let prev=-1;
      for(const [i,k] of keys.entries()){
        prev=k.at=i===0?0:Math.min(frames-keys.length+i+1,Math.max(prev+1,Math.round(k.at*frames/last)));
      }
    }
    return true;
  }
  function structure(m) {
    const b=m?.radio?.hud, g=m?.goals?.hud;
    const array=a=>Array.isArray(a)&&a.every(object);
    if(!object(b)||!object(b.cast)||!Object.values(b.cast).every(object)||
       !array(b.nodes)||!b.nodes.length||b.nodes.length>512||!array(g?.goals)||!g.goals.length||
       (b.bubbles!==undefined&&!array(b.bubbles))||g.goals.some(d=>d.marker!==undefined&&!object(d.marker))||
       !array(m.layout)||!array(m.flow?.stages)||!m.flow.stages.length||!Array.isArray(m.radio.files||[])||
       b.nodes.some(n=>!key(n.id)||!own(kinds,n.op)||(n.op==='choice'&&!array(n.options)))||
       (b.skies!==undefined&&(!object(b.skies)||!Object.values(b.skies).every(object)))||
       b.nodes.some(n=>n.shot!==undefined&&(!object(n.shot)||shotTracks.some(k=>n.shot[k]!==undefined&&!array(n.shot[k]))))||
       (b.flags&&!object(b.flags)))throw Error('文件结构不符合剧情工坊格式，请选择含有 Plugins 和 flow.json 的工程。');
    if(new Set(b.nodes.map(n=>n.id)).size!==b.nodes.length)throw Error('工程里有重复节点编号，请先修正。');
    tactics.structure(m);
    return m;
  }
  // A shared dialogue graph can have different entry points on different
  // maps. Keep the map checks scoped to actual users of a node or a line.
  function stageUsers(m){
    const uses={nodes:new Map(),bubbles:new Map(),goals:new Map()};
    const pages=new Map(m.radio.hud.nodes.map(n=>[n.id,n]));
    for(const stage of m.flow.stages){
      const entry=tactics.sheets(m).find(x=>x.id===stage.id)?.entry||m.radio.hud.start;
      const add=(kind,id)=>{
        if(!id)return;
        const index=uses[kind];
        if(!index.has(id))index.set(id,new Set());
        index.get(id).add(stage);
      };
      const pending=[entry],seen=new Set();
      while(pending.length){
        const id=pending.pop(),page=pages.get(id);
        if(!page||seen.has(id))continue;
        seen.add(id);add('nodes',id);add('bubbles',page.bubble);
        pending.push(...targets(page));
      }
      const b=tactics.bank(m,stage.id);
      for(const mark of b?.marks||[])add('goals',mark.goal);
      for(const r of b?.events||[]){
        add('bubbles',r.say);add('goals',r.goal);
        if(tactics.goals.includes(r.on))add('goals',r.key);
      }
    }
    return uses;
  }
  function lint(m,resources,metadata={}) {
    const errors=[],book=m.radio.hud, defs=m.goals.hud, goals=defs.goals;
    const ids=new Map(book.nodes.map(n=>[n.id,n]));
    const uses=stageUsers(m),knownMaps=new Map();
    for(const s of m.flow.stages){
      const wp=metadata.maps?.[s.map]??(s===m.flow.stages[0]?metadata.points:undefined);
      if(wp&&Object.keys(wp).length)knownMaps.set(s.map,wp);
    }
    const checkLocation=(kind,id,number,check,label)=>{
      if(!int(number,0,2147483647)||!knownMaps.size)return;
      const stages=uses[kind].get(id);
      if(!stages){
        // External Lua can activate this record on any of the maps.
        if(!Array.from(knownMaps.values()).some(v=>own(v,number)))check('地图缺少'+label+number);
        return;
      }
      const missing=Array.from(stages).filter(s=>knownMaps.has(s.map)&&!own(knownMaps.get(s.map),number));
      if(missing.length)check((missing.length>1?missing[0].id+' 等 '+missing.length+' 关':missing[0].id)+' 缺少'+label+number);
    };
    const assets=new Set(m.radio.files||[]);
    const say=(tab,id,message,warn=false)=>errors.push({tab,id,message,warn});
    const err=(id,message,warn)=>say('nodes',id,message,warn);
    if(!ids.has(book.start))say('meta','start','起始节点不存在');
    if(book.auto!==undefined && typeof book.auto!=='boolean')say('meta','auto','自动继续开关必须为布尔值');
    if(!int(book.typingMs??40,0,150))say('meta','typingMs','每个字的间隔范围为 0 到 150 毫秒');
    if(!int(book.frameMs??32,1,1000)||(book.frameMs??32)!==(defs.frameMs??32))say('meta','clock','通讯和任务需要相同的帧长');
    for(const k of ['flow','radio','layout','goals'])if(tactics.bytes(m[k])>tactics.fileLimit)
      say('meta','files',paths[k]+' 超过单文件 256 KiB 上限，请精简或分卷');
    if(assets.size>256)say('meta','files','单插件资源上限为 256 项');
    for(const f of assets)if(!file(f)||(resources&&!resources.has(f)))say('meta','files','缺少或不支持的文件 '+f);
    for(const [name,v] of Object.entries(book.flags||{}))if(!key(name)||!int(v,-2147483647,2147483647))say('meta','flags','变量无效 '+name);
    const cast=Object.entries(book.cast);
    if(!int(cast.length,1,12))say('cast','','角色需要 1 到 12 位');
    for(const [id,c] of cast) {
      const check=msg=>say('cast',id,msg);
      if(!key(id)||!text(c.name,6)||!text(c.role,16))check('姓名限 6 字，身份限 16 字，均不能为空');
      if(c.color && !/^#[0-9a-f]{6}$/i.test(c.color))check('请使用六位颜色值');
      if(c.portrait){
        const w=m.layout.find(w=>w.id===c.portrait && w.kind==='image');
        if(!w||!file(w.image)||!(/\.png$/i.test(w.image))||(resources&&!resources.has(w.image)))check('找不到角色头像 '+(w?.image||c.portrait));
        if(cast.filter(([,s])=>s.portrait===c.portrait).length>1)check('两位角色不能占用同一头像控件');
      }
    }
    const calloutIds=new Set();
    const line=(v,n)=>text(v,n)&&!/[\u0000-\u001f\u007f-\u009f]/.test(v);
    const fieldStyle=(v,check)=>{
      if(v.color!==undefined&&!/^#[A-Fa-f0-9]{6}$/.test(v.color))check('强调色需要六位十六进制颜色');
      if(v.lift!==undefined&&!int(v.lift,0,180))check('标注上移范围为 0 到 180 像素');
    };
    if(book.bubbles?.length>128)say('bubbles','','气泡最多 128 条');
    for(const b of book.bubbles||[]){
      const check=msg=>say('bubbles',b.id,msg);
      if(!key(b.id)||calloutIds.has(b.id))check('气泡编号缺失或重复');
      calloutIds.add(b.id);
      if(!line(b.text,48))check('气泡正文限 1 到 48 字，不能手动换行');
      if(b.speaker!==undefined&&!line(b.speaker,10))check('发言人限 1 到 10 字，留空可隐藏');
      if(b.frames!==undefined&&!int(b.frames,1,5400))check('气泡时长限 1 到 5400 帧');
      if(b.subject!==undefined){
        if(!int(b.subject,1,4)||b.waypoint!==undefined)check('气泡只能绑定一个单位槽或路径点');
      }else if(!int(b.waypoint,0,2147483647))check('请检查气泡路径点 '+(b.waypoint??''));
      else checkLocation('bubbles',b.id,b.waypoint,check,'气泡路径点 ');
      fieldStyle(b,check);
    }
    const goalIds=new Set();
    if(!int(goals.length,1,20))say('goals','','目标需要 1 到 20 个');
    if(!text(defs.title||'行动目标',12))say('goals','','任务栏标题请控制在 12 字以内');
    for(const g of goals) {
      const check=msg=>say('goals',g.id,msg);
      if(!key(g.id)||goalIds.has(g.id))check('目标编号缺失或重复');
      goalIds.add(g.id);
      if(!text(g.title,9))check('目标名称限 1 到 9 字');
      if(g.kind!=='main'&&g.kind!=='side')check('目标类型无效');
      if(g.waypoint!==undefined){
        if(!int(g.waypoint,0,2147483647))check('定位目标需要有效的地图路径点');
        else checkLocation('goals',g.id,g.waypoint,check,'任务路径点 ');
      }
      if(g.marker!==undefined){
        const p=g.marker;
        if(!object(p)||!own(markerIcons,p.icon??'move'))check('请选择有效的战场标记图标');
        if(g.waypoint===undefined)check('战场标记需要定位路径点');
        if(object(p)){
          if(!line(p.text??g.title,p.progress?5:14))check(p.progress?'带进度的标记简称限 1 到 5 字':'标记简称限 1 到 14 字');
          if((p.edge!==undefined&&typeof p.edge!=='boolean')||(p.progress!==undefined&&typeof p.progress!=='boolean'))
            check('请检查屏外指引和标记进度开关');
          if(p.progress&&!g.max)check('显示进度需要数值或倒计时目标');
          fieldStyle(p,check);
        }
      }
      if(new TextEncoder().encode(g.hint||'').length>512)check('提示过长，限 512 字节');
      if(!int(g.max??1,1,999999)||(g.timer&&(!g.max||g.manual||g.max>359999)))check('进度上限无效，倒计时须自动结算');
    }
    if(m.flow.plugin==='ice.beacon'&&!metadata.scripted){
      for(const id of station.pages)if(!ids.has(id))
        say('meta','flow','十七站关卡脚本引用节点 '+id+'，保留原编号或一并调整关卡脚本',true);
      for(const id of station.goals)if(!goalIds.has(id))
        say('meta','flow','十七站关卡脚本需要任务 '+id+'，请检查关卡脚本',true);
      const fires=new Set(book.nodes.filter(n=>n.op==='cue').map(n=>n.name));
      for(const id of ['dispatch','stand','victory','defeat'])if(!fires.has(id))
        say('meta','flow','十七站缺少事件 '+id+'，请检查战斗与结算条件',true);
    }
    for(const n of book.nodes) {
      const check=(msg,warn)=>err(n.id,msg,warn);
      const {op}=n;
      for(const id of targets(n))if(!ids.has(id))check('找不到后续节点 '+(id||'〈空〉'));
      if(n.bubble!==undefined){
        if(!calloutIds.has(n.bubble))check('找不到战场气泡 '+n.bubble);
        if(!['line','choice','cue','pause'].includes(op)||n.shot?.mode==='movie')check('气泡适用于事件、等待、非过场对白和选择节点');
      }
      if(n.shot){
        for(const msg of shotIssues(n,book.skies))check(msg);
        if(Array.isArray(n.shot.camera))for(const wp of new Set(n.shot.camera.map(k=>k?.waypoint)))
          checkLocation('nodes',n.id,wp,check,'分镜路径点 ');
      }
      if(n.camera&&(!['choice','card','line'].includes(op)||!int(n.camera.waypoint,0,2147483647)||
        !int(n.camera.speed??0,0,4)))check('镜头需要有效路径点和速度');
      if(n.camera)checkLocation('nodes',n.id,n.camera.waypoint,check,'路径点 ');
      if(n.voice && (!voice(n.voice)||!assets.has(n.voice)||!['line','choice'].includes(op)))check('配音需要已声明的本地 WAV');
      if(n.voice&&metadata.durations&&own(metadata.durations,n.voice)){
        const seconds=metadata.durations[n.voice];
        if(!(seconds>0))check('需要 4 MiB 内的 PCM16 WAV，单或双声道，8–48 kHz，最长 30 秒');
        else if((n.frames??(op==='line'?90:Infinity))*(book.frameMs??32)<seconds*1000)
          check('自动切换会打断这句配音，可延长节点时间',true);
      }
      if(['line','choice'].includes(op)){
        if(!own(book.cast,n.who))check('未找到说话人');
        if(!text(n.text,60))check('单句限 1 到 60 字，换行请分成两句');
      }
      if(op==='card'&&(!text(n.title,14)||!text(n.caption,18)||!text(n.text,23)))check('场景字幕需填写抬头、标题和正文，分别限 18、14、23 字');
      if(['card','pause'].includes(op)||n.frames!==undefined)
        if(!int(n.frames,1,54000))check('时长需为 1 到 54000 之间的整数帧');
      if(op==='choice'){
        if(!int(n.options.length,2,3)||n.options.some(o=>!text(o.text,n.options.length===3?7:10)))check('每个决定需要 2 或 3 个选项，两选项限 10 字，三选项限 7 字');
        if(n.frames!==undefined&&!int(n.default,1,n.options.length))check('请选择超时后的默认路径');
      }
      if(['branch','set'].includes(op)&&(!key(n.var)||!int(n.value,-2147483647,2147483647)))check('变量名或变量值无效');
      if(op==='await'&&!key(n.signal))check('请输入有效的信号名');
      if(op==='cue'){
        if(!key(n.name))check('请输入有效的事件名');
        else if(!own(cueNames,n.name))check('请在关卡逻辑里接收事件 '+n.name,true);
        if(n.name==='objective'){
          if(!goalIds.has(n.data?.id))check('目标事件没有对应的任务');
          if(!['start','restart','hide','done','failed','set','add'].includes(n.data?.op))check('任务操作无效');
          if(['set','add'].includes(n.data?.op)&&!int(n.data.value,-999999,999999))check('任务数值超出允许范围');
        }
      }
    }
    const explored=new Set(), pending=[book.start,...(metadata.entries||[]),...tactics.sheets(m).map(s=>s.entry).filter(Boolean)];
    while(pending.length) {
      const id=pending.pop(), n=ids.get(id);
      if(!n||explored.has(id))continue;
      explored.add(id);
      pending.push(...targets(n));
    }
    for(const id of ids.keys())if(!explored.has(id))err(id,'从起点无法到达，若由脚本唤起可保留',true);
    // A zero-time circuit never yields. A sequence of skippable lines may
    // form a second kind of circuit and has a runtime transition fuse.
    function loops(skip) {
      const visited=new Set(),stack=new Set();
      function visit(id) {
        if(stack.has(id)){err(id,skip?'跳读路径可能循环，请加一个必读节点':'事件或变量形成即时循环',skip);return}
        const n=ids.get(id);
        if(!n||visited.has(id))return;
        visited.add(id);
        if(['choice','await','end'].includes(n.op)||(['line','pause','card'].includes(n.op)&&(!skip||n.required)))return;
        stack.add(id);
        for(const k of targets(n))visit(k);
        stack.delete(id);
      }
      for(const id of ids.keys())visit(id);
    }
    loops(false);
    if(!errors.some(e=>!e.warn))loops(true);
    if(!m.flow.title?.trim()||!m.flow.stages[0].title?.trim())say('meta','flow','请填写战役名和关卡名');
    return errors.concat(tactics.lint(m,metadata));
  }
  const short=n=>n.op==='card'?n.title:n.text||(n.op==='cue'?cueNames[n.name]||n.name:
    n.op==='await'?n.signal:n.op==='pause'?n.frames+' 帧':n.op==='end'?'场景结束':
    n.var+(n.op==='set'?' ← ':' = ')+n.value);
  return {tactics,stageUsers,markerIcons,shotModes,curves,weatherFields,shotLength,shotIssues,retimeShot,clone,kinds,cueNames,paths,station,key,len,int,text,file,voice,targets,rename,insert,remove,structure,lint,unique,short,own};
})();
if(typeof module!=='undefined' && module.exports) module.exports=Story;
