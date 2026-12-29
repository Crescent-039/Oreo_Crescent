/* Shared by the editor and Node tests. No simulation or DOM access. */
const StoryTactics = (() => {
  'use strict';
  const tabs={marks:'标绘',cast:'演员',tracks:'动作',events:'事件'};
  const caps={marks:24,cast:32,tracks:32,events:96};
  const shapes={circle:'圆形区域',box:'矩形区域',route:'引导路线'};
  const forms={point:'同一点',column:'沿 X 展开',rank:'沿 Y 展开',diagonal:'对角纵列',wedge:'楔形'};
  const ops={move:'移动',assault:'攻击移动',retreat:'撤往安全点',wait:'原地等待',turn:'转向',guard:'警戒',attack:'攻击角色',signal:'发送信号'};
  const triggers={start:'关卡开始',active:'目标开始',done:'目标完成',failed:'目标失败',enter:'进入区域',leave:'离开区域',
    near:'靠近演员',hurt:'遭到伤害',low:'生命告急',lost:'阵亡或失控',page:'对白页出现',cue:'演出事件',signal:'关卡信号',complete:'动作完成',abort:'动作中断'};
  const sensors=['enter','leave','near','hurt','low','lost'], goals=['active','done','failed'], ends=['complete','abort'];
  const movement=op=>['move','assault','retreat'].includes(op);
  const own=(o,k)=>Object.prototype.hasOwnProperty.call(o,k);
  const obj=x=>x!==null && typeof x==='object' && !Array.isArray(x);
  const key=x=>typeof x==='string' && /^[a-zA-Z][a-zA-Z0-9_.-]{0,47}$/.test(x);
  const int=(v,a,b)=>Number.isInteger(v)&&v>=a&&v<=b;
  const bit=x=>x===undefined || typeof x==='boolean';
  const tuple=(a,n,m)=>Array.isArray(a)&&int(a.length,n,m);
  const sheets=p=>p.tactics?.hud.sheets||[];
  const bank=(p,id)=>{
    const sheet=sheets(p).find(v=>v.id===id);
    if(!sheet)return null;
    const data=p.tactics;
    return {marks:sheet.marks,cast:data['act_'+id].cast,tracks:data['act_'+id].tracks,events:data['events_'+id]};
  };
  const list=rows=>Array.isArray(rows)&&rows.every(x=>obj(x)&&key(x.id))&&new Set(rows.map(v=>v.id)).size===rows.length;
  function structure(p) {
    if(p.tactics===undefined)return;
    const t=p.tactics;
    if(!list(p.flow.stages)||p.flow.stages.some(s=>s.requires!==undefined&&!Array.isArray(s.requires)))throw Error('战役关卡编号或前置关卡不符合格式。');
    if(!obj(t)||!obj(t.hud)||!list(t.hud.sheets))throw Error('战场编排需要有效的关卡表，编号不能重复。');
    for(const s of sheets(p)){
      const b=t['act_'+s.id];
      if(!list(s.marks)||!list(b?.cast)||!list(b?.tracks)||!list(t['events_'+s.id])||
         s.marks.some(g=>!Array.isArray(g.points))||b.tracks.some(v=>!Array.isArray(v.actors)||!Array.isArray(v.steps)||!v.steps.every(obj)))
        throw Error('请检查 '+s.id+' 的标绘、演员、动作和事件格式，编号不能重复。');
    }
  }
  function addStage(p,id,from) {
    const t=p.tactics,s=p.flow.stages.find(s=>s.id===id);
    if(!t||!s||!key(id)||sheets(p).length>=128||bank(p,id)||own(t,'act_'+id)||own(t,'events_'+id))throw Error('请选择尚未配置的关卡，最多 128 关。');
    const b=from?JSON.parse(JSON.stringify(bank(p,from))):{marks:[],cast:[],tracks:[],events:[]};
    if(!b)throw Error('没找到要复制的关卡。');
    const entry=sheets(p).find(a=>a.id===from)?.entry;
    t.hud.sheets.push({id,title:s.title,marks:b.marks,...(entry?{entry}:{})});
    t['act_'+id]={cast:b.cast,tracks:b.tracks};
    t['events_'+id]=b.events;
  }


  function cloneStage(p,from,id) {
    const stages=p.flow.stages;
    const origin=stages.find(v=>v.id===from);
    if(!origin||!bank(p,from))throw Error('请先建立本关的战场编排。');
    if(!/^[a-z][a-z0-9_-]{0,47}$/.test(id)||stages.some(v=>v.id===id)||stages.length>=128)
      throw Error('请选择新编号，以小写字母开头，最多 48 位，允许数字、短横线和下划线。');
    const stage=JSON.parse(JSON.stringify(origin));
    stage.id=id;stage.title=Array.from(origin.title).slice(0,71).join('')+' · 副本';
    delete stage.tutorial;
    if(origin===stages.at(-1))delete stage.requires;
    else stage.requires=[from];
    stages.push(stage);
    try{addStage(p,id,from)}catch(e){stages.pop();throw e}
  }
  function removeStage(p,id) {
    const a=p.flow.stages,i=a.findIndex(x=>x.id===id);
    if(i<=0)throw Error('保留战役第一关。');
    if(a.some((x,j)=>j!==i&&x.requires?.includes(id)))throw Error('有其他关卡要求先通过此关，请先调整解锁条件。');
    a.splice(i,1);
    const t=p.tactics;
    t.hud.sheets=t.hud.sheets.filter(v=>v.id!==id);
    delete t['act_'+id];delete t['events_'+id];
  }
  function dependencies(p,stage){
    const stages=p.flow.stages,i=stages.findIndex(v=>v.id===stage.id);
    return stage.requires??(i>0?[stages[i-1].id]:[]);
  }
  // Story flow only allows earlier prerequisites. Keep malformed edges out of
  // the layout while the editor reports them through the ordinary lint list.
  function chapterGraph(p) {
    const known=new Map(),tiers=[],edges=[];
    const nodes=p.flow.stages.map((stage,index)=>{
      const refs=dependencies(p,stage);
      const parents=Array.from(new Set(refs)).map(id=>known.get(id)).filter(Boolean);
      const level=parents.reduce((n,x)=>Math.max(n,x.level+1),0);
      const row=tiers[level]??=[];
      const node={stage,index,level,count:parents.length,invalid:parents.length!==refs.length};
      for(const from of parents)edges.push({from,to:node});
      row.push(node);known.set(stage.id,node);
      return node;
    });
    for(const row of tiers)row.forEach((node,i)=>{node.column=i-(row.length-1)/2});
    return {nodes,edges,depth:tiers.length,width:Math.max(0,...tiers.map(row=>row.length))};
  }
  const encoded=new TextEncoder(),fileLimit=256*1024;
  function documentJSON(value){
    const pretty=JSON.stringify(value,null,2)+'\n';
    // Preserve readable documents when they fit. Whitespace cannot take
    // precedence over usable content near the workshop's file limit.
    return encoded.encode(pretty).length<=fileLimit?pretty:JSON.stringify(value)+'\n';
  }
  function bytes(value){return encoded.encode(documentJSON(value)).length}
  const size=p=>bytes(p.tactics);
  // Mirror the integer destination offsets used by story.tactics.
  // These are order destinations. Obstacles remain the pathfinder's job.
  function formation(anchor,step,count) {
    if(!anchor||!movement(step?.op))return [];
    const spacing=step.spacing??1;
    return Array.from({length:count},(_,k)=>{
      const i=k+1;
      let x=0,y=0;
      if(step.form==='column')x=k;
      if(step.form==='rank')y=k;
      if(step.form==='diagonal')x=y=i-Math.floor((count+1)/2);
      if(step.form==='wedge'){x=Math.floor(i/2);y=(i%2?1:-1)*x}
      return [anchor[0]+x*spacing,anchor[1]+y*spacing];
    });
  }
  function campaignChecks(p,report){
    const seen=new Set();
    const text=(s,n,required)=>typeof s==='string'&&(!required||!!s.trim())&&!/[\u0000-\u001f\u007f]/.test(s)&&Array.from(s).length<=n;
    for(const s of p.flow.stages){
      const issue=msg=>report(s.id,'chapter','',msg);
      if(!/^[a-z][a-z0-9_-]{0,47}$/.test(s.id)||seen.has(s.id))issue('关卡编号无效或重复');
      if(!text(s.title,80,true)||!text(s.objective,160,true)||!text(s.briefing??'',1024,false))issue('请检查关卡名、目标与简报的长度、换行或空白内容');
      if(!int(s.reward??0,0,1000000))issue('关卡奖励应为 0 到 1000000');
      if(!bit(s.tutorial))issue('教学关应为是或否');
      if(!/^project\/[A-Za-z0-9_-][A-Za-z0-9_.-]*\.(?:map|mpr|yrm)$/i.test(s.map)&&s.map!=='sample/breakwater.map')issue('请填写工程内的地图路径');
      const req=dependencies(p,s);
      if(!Array.isArray(req)||new Set(req).size!==req.length||!req.every(k=>seen.has(k)))issue('前置关卡必须提前声明且不能重复');
      seen.add(s.id);
    }
  }

  // Edges retain their owning record and key, so rename and delete checks
  // operate on exactly the same set of references across all chapters.
  function references(p,kind,id,scope) {
    const out=[];
    for(const s of sheets(p)){
      if(scope&&s.id!==scope)continue;
      const b=bank(p,s.id);
      function ref(tab,v,o,prop) {
        if(o[prop]===id)out.push({stage:s.id,tab,id:v.id,o,prop});
      }
      if(kind==='nodes')ref('chapter',s,s,'entry');
      if(kind==='goals')for(const g of b.marks)ref('marks',g,g,'goal');
      if(kind==='cast')for(const v of b.tracks){
        v.actors.forEach((_,i)=>ref('tracks',v,v.actors,i));
        for(const a of v.steps)if(a.op==='attack')ref('tracks',v,a,'target');
      }
      for(const r of b.events){
        const point=prop=>ref('events',r,r,prop);
        if(kind==='marks'){point('mark');point('zone')}
        if(kind==='cast'){point('actor');point('speaker');point('target')}
        if(kind==='tracks'){point('track');if(ends.includes(r.on))point('key')}
        if(kind==='goals'){point('goal');if(goals.includes(r.on))point('key')}
        if(kind==='nodes'&&r.on==='page')point('key');
        if(kind==='bubbles')point('say');
      }
    }
    return out;
  }
  function rename(p,kind,before,after,scope,scripted=false) {
    const b=bank(p,scope),rows=b?.[kind],x=rows?.find(v=>v.id===before);
    if(required(p,scope,kind,before,scripted))throw Error('关卡脚本使用了此编号。');
    if(!x||!key(after)||rows.some(y=>y!==x&&y.id===after))throw Error('请用字母开头的不重复编号，可包含数字、点、横线和下划线。');
    for(const e of references(p,kind,before,scope))e.o[e.prop]=after;
    x.id=after;
  }
  const fixed={cast:['hq','lead','second','last','doctor','left','right','reserve'],marks:['intake'],tracks:['stage','march','bringHome','reinforce']};
  const required=(p,stage,kind,id,scripted=false)=>!scripted&&p.flow.plugin==='ice.beacon'&&!!bank(p,stage)&&!!fixed[kind]?.includes(id);
  function lint(p,meta={}) {
    if(p.tactics===undefined)return [];
    const out=[],stages=p.flow.stages,first=stages[0].id;
    const goalIds=new Set(p.goals.hud.goals.map(x=>x.id));
    const lines=new Map((p.radio.hud.bubbles||[]).map(x=>[x.id,x]));
    const pages=new Set(p.radio.hud.nodes.filter(n=>['line','card','choice'].includes(n.op)).map(x=>x.id));
    const cues=new Set(p.radio.hud.nodes.filter(n=>n.op==='cue').map(x=>x.name));
    const report=(stage,kind,id,message,warn=false)=>out.push({tab:'tactics',stage,kind,id,message:[stage,id].filter(Boolean).join(' / ')+'　'+message,warn});
    function weight(o){
      let n=0;
      const queue=[o];
      while(queue.length && n<=4096){const a=queue.pop();n++;if(a && typeof a==='object')for(const x of Object.values(a))queue.push(x)}
      return n;
    }
    if(sheets(p).length>128)report(first,'marks','','一份战场配置最多 128 关');
    campaignChecks(p,report);
    if(size(p)>fileLimit)report(first,'marks','','战场配置超过单文件 256 KiB 上限，请精简或分卷');
    for(const stage of stages){
      if(!bank(p,stage.id))report(stage.id,'marks','','本关尚未建立战场编排',meta.scripted||p.flow.plugin!=='ice.beacon');
      if(meta.maps&&!own(meta.maps,stage.map)&&stage.map!=='sample/breakwater.map')
        report(stage.id,'chapter','','没有读到地图 '+stage.map+'，请将地图放入 Maps 后重新打开工程',true);
    }
    for(const s of sheets(p)){
      const b=bank(p,s.id),cfg=stages.find(x=>x.id===s.id);
      const pts=meta.maps?.[cfg?.map]||(s.id===first?meta.points:null);
      const resolved=pts && Object.keys(pts).length>0;
      const wp=n=>int(n,0,2147483647)&&(!resolved||own(pts,n));
      const marks=new Map(b.marks.map(g=>[g.id,g])),actors=new Set(b.cast.map(a=>a.id)),tracks=new Set(b.tracks.map(a=>a.id));
      const issue=(kind,id,message,warn)=>report(s.id,kind,id,message,warn);
      const names=new Map();
      if(weight(s)>4096)issue('marks','','单关标绘数据太多，请精简点数');
      if(s.entry!==undefined&&!p.radio.hud.nodes.some(n=>n.id===s.entry))issue('chapter','','找不到本关开场节点 '+s.entry);
      if(!cfg)issue('marks','','在战役关卡表中找不到此编号');
      if(!resolved && meta.maps && b.marks.length)issue('marks','','未读取本关地图，只能检查路径点编号格式',true);
      for(const k of Object.keys(tabs)){
        if(b[k].length>caps[k])issue(k,'',tabs[k]+'上限为 '+caps[k]+' 项');
        for(const x of b[k])if(x.title!==undefined&&(typeof x.title!=='string'||Array.from(x.title).length>48))issue(k,x.id,'名称请保持在 48 字内');
        for(const id of fixed[k]||[])if(required(p,s.id,k,id,meta.scripted)&&!b[k].some(v=>v.id===id))issue(k,'','关卡脚本需要 '+id);
      }
      if(weight(p.tactics['act_'+s.id])>4096)issue('tracks','','本关动作总量超出上限，请拆成小关');
      if(weight(b.events)>4096)issue('events','','本关事件总量超出上限，请拆成小关');
      for(const g of b.marks){
        const err=m=>issue('marks',g.id,m);
        const circle=g.kind==='circle',route=g.kind==='route';
        if(!own(shapes,g.kind)||!tuple(g.points,circle?1:2,route?16:circle?1:2))err('区域和路径点数量不匹配');
        if(circle?!int(g.radius,1,24):g.radius!==undefined)err('只有圆形区域使用半径，范围 1 到 24 格');
        if(!/^#[0-9a-f]{6}$/i.test(g.color)||!int(g.opacity??100,1,100)||![g.animated,g.triggerOnly,g.initial].every(bit))err('请检查颜色、透明度和显示开关');
        if(g.goal!==undefined&&!goalIds.has(g.goal))err('找不到关联目标 '+g.goal);
        if((g.goal&&g.initial)||(g.triggerOnly&&(route||g.goal||g.initial)))err('纯触发区不显示，目标标绘由目标状态控制');
        if(required(p,s.id,'marks',g.id,meta.scripted)&&route)err('进站判定需要区域');
        for(const [i,n] of g.points.entries()){
          if(!wp(n)){err('地图缺少路径点 '+n);continue}
          if(i===0)continue;
          const a=pts?.[g.points[i-1]],c=pts?.[n];
          if(n===g.points[i-1]||(a&&c&&a[0]===c[0]&&a[1]===c[1]))err('相邻路径点不能重叠');
          if(a&&c&&!route&&(Math.abs(a[0]-c[0])>=48||Math.abs(a[1]-c[1])>=48))err('矩形每边最多 48 格');
        }
      }
      for(const a of b.cast){
        if(!a.type){
          if(required(p,s.id,'cast',a.id,meta.scripted)&&['lead','second','last'].includes(a.id))
            issue('cast',a.id,'十七站需要在开局找到三辆运输车，请设置单位类型和序号');
          continue;
        }
        const err=m=>issue('cast',a.id,m);
        if(!key(a.type)||!int(a.ordinal??1,1,128)||!bit(a.human))err('检查单位类型、所属筛选和序号');
        const selector=[String(a.type).toUpperCase(),!!a.human,a.ordinal||1].join('|');
        if(names.has(selector))err('与 '+names.get(selector)+' 选择了同一个单位');
        names.set(selector,a.id);
      }
      for(const v of b.tracks){
        const err=m=>issue('tracks',v.id,m);
        if(!tuple(v.actors,1,8)||new Set(v.actors).size!==v.actors.length||!v.actors.every(x=>actors.has(x)))err('请选择 1 到 8 位不同的已登记演员');
        if(!tuple(v.steps,1,32))err('每个动作需要 1 到 32 步');
        v.steps.forEach((a,i)=>{
          const bad=m=>err('第 '+(i+1)+' 步，'+m);
          if(!own(ops,a.op))bad('未知指令');
          else if(movement(a.op)){
            if(!wp(a.to))bad('找不到目的地 '+a.to);
            if(!own(forms,a.form??'point')||!int(a.spacing??1,1,5)||!int(a.range??1,0,8))bad('检查队形、间距和容差');
            if(!int(a.retry??90,0,900)||!int(a.timeout??900,1,18000))bad('检查重试间隔和超时帧数');
          }else if(a.op==='turn'&&!int(a.dir,0,255))bad('朝向应为 0 到 255');
          else if(a.op==='wait'&&!int(a.frames,1,18000))bad('等待时间应为 1 到 18000 帧');
          else if(a.op==='signal'&&!key(a.key))bad('请指定有效的信号名');
          else if(a.op==='attack'&&(!actors.has(a.target)||v.actors.includes(a.target)))bad('请指定队外演员作为攻击目标');
        });
      }
      for(const r of b.events){
        const err=(m,w=false)=>issue('events',r.id,m,w);
        if(!own(triggers,r.on))err('请选择事件来源');
        else if(sensors.includes(r.on)){
          if(!actors.has(r.actor))err('缺少被观察的演员');
          if(['enter','leave'].includes(r.on)&&(!marks.has(r.zone)||marks.get(r.zone).kind==='route'))err('区域触发只能使用圆形或矩形');
          if(r.on==='near'&&(!actors.has(r.target)||r.target===r.actor||!int(r.range,1,48)))err('靠近条件需要另一位演员和 1 到 48 格距离');
          if(r.on==='low'&&!int(r.percent,1,99))err('生命百分比应为 1 到 99');
        }else if(r.on!=='start'){
          if(!key(r.key))err('缺少触发编号');
          if(goals.includes(r.on)&&!goalIds.has(r.key))err('找不到触发任务 '+r.key);
          if(ends.includes(r.on)&&!tracks.has(r.key))err('找不到触发动作 '+r.key);
          if(r.on==='page'&&!pages.has(r.key))err('找不到触发页面 '+r.key);
          if(r.on==='cue'&&!cues.has(r.key))err('找不到演出事件 '+r.key);
          if(ends.includes(r.on)&&r.track===r.key&&(r.times??1)>1)err('此动作可能自行重复，请确认执行次数',true);
        }
        if(r.goal!==undefined&&!goalIds.has(r.goal))err('找不到前置目标 '+r.goal);
        if(r.goal===r.key&&['done','failed'].includes(r.on))err('目标已经结束，不能同时要求该目标进行中');
        if(!r.say&&!r.track&&!r.mark)err('至少选择一项响应');
        if(r.say!==undefined&&!lines.has(r.say))err('找不到气泡 '+r.say);
        if(r.speaker!==undefined&&(!actors.has(r.speaker)||!lines.get(r.say)?.subject))err('演员发言需要有效演员和跟随单位的气泡');
        if(r.track!==undefined&&!tracks.has(r.track))err('找不到响应动作 '+r.track);
        if(r.mark!==undefined){
          const g=marks.get(r.mark);
          if(!g||g.goal||g.triggerOnly||typeof r.show!=='boolean')err('只能显示或收起手动控制的标绘');
        }
        if(!int(r.delay??0,0,18000)||!int(r.cooldown??0,0,18000)||!int(r.times??1,1,99))err('检查延迟、冷却和次数');
        if(!int(r.priority??4,1,9)||!int(r.ttl??120,1,1800))err('检查优先级和排队时限');
      }
    }
    return out;
  }
  return {sheets,bank,documentJSON,bytes,fileLimit,formation,addStage,cloneStage,dependencies,chapterGraph,removeStage,size,structure,lint,references,rename,required,tabs,caps,shapes,forms,ops,triggers,sensors,goals,ends,movement};
})();
if(typeof module!=='undefined'&&module.exports)module.exports=StoryTactics;
