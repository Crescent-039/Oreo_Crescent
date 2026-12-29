/* Offline battlefield desk. Map bytes and Lua never enter the document. */
const StoryBoard=(()=>{
  'use strict';
  const D=StoryTactics;
  const esc=v=>String(v??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const color=v=>/^#[0-9a-f]{6}$/i.test(v)?v:'#61e2ca';
  const btn=(op,s,v='',cls='',tip='')=>'<button type="button" data-act="'+op+'" data-val="'+esc(v)+'" class="'+cls+'" title="'+esc(tip||s)+'">'+esc(s)+'</button>';
  const opt=(k,t,val)=>'<option value="'+esc(k)+'"'+(String(k)===String(val)?' selected':'')+'>'+esc(t)+'</option>';
  const opts=(obj,val)=>Object.entries(obj).map(([k,t])=>opt(k,t,val)).join('');
  const row=(text,field,sub='')=>'<label class="field"><span class="label">'+esc(text)+'<small>'+esc(sub)+'</small></span>'+field+'</label>';
  const grid=(...fields)=>'<div class="fields">'+fields.join('')+'</div>';
  const ask=(text,key,v,max=48)=>row(text,'<input data-set="'+key+'" maxlength="'+max+'" value="'+esc(v)+'">');
  const num=(text,key,v,min,max,unit='')=>row(text,'<input type="number" data-set="'+key+'" value="'+esc(v)+'" min="'+min+'" max="'+max+'">',unit);
  const check=(text,k,val)=>'<label class="check"><input type="checkbox" data-set="'+k+'"'+(val?' checked':'')+'>'+esc(text)+'</label>';
  const select=(key,v,items,tip='')=>'<select aria-label="'+esc(tip||key)+'" data-set="'+key+'">'+
    (v!==undefined&&!Story.own(items,v)?opt(v,'缺少 · '+v,v):'')+opts(items,v)+'</select>';
  const choice=(text,key,v,items)=>row(text,select(key,v,items,text));
  const aux=(text,title='')=>'<p class="boardNote">'+(title?'<b>'+esc(title)+'</b><br>':'')+esc(text)+'</p>';
  const section=(label,html)=>'<section class="boardBlock"><h3>'+esc(label)+'</h3>'+html+'</section>';
  const names=rows=>Object.fromEntries(rows.map(v=>[v.id,(v.title||v.id)+(v.title?' · '+v.id:'')]));
  const tableRows=(rows,cb)=>Object.fromEntries(rows.map(x=>[x.id,cb(x)]));
  const short=x=>Array.from(String(x||'')).slice(0,15).join('');
  const seconds=(v,p)=>((v??0)*(p.radio.hud.frameMs||32)/1000).toFixed(1)+' 秒';
  const pointTitle=(n,pts)=>'P'+n+(pts[n]?'   /   '+pts[n].join(', '):'');
  const unlinked=(b)=>b.marks.filter(g=>!g.triggerOnly&&!g.goal);
  const markers={marks:'◇',cast:'◎',tracks:'↗',events:'⚡'};
  const tmpl={marks:'标绘',cast:'演员',tracks:'动作组',events:'事件'};
  const get=(a,id)=>a.find(v=>v.id===id);
  function info(k,v) {
    if(k==='marks')return [D.shapes[v.kind]||'标绘',v.triggerOnly?'仅触发':v.goal||'手动'].join(' · ');
    if(k==='cast')return v.type?v.type+'   /   第 '+(v.ordinal||1)+' 个':'由关卡脚本绑定';
    if(k==='tracks')return v.actors.length+' 人 · '+v.steps.length+' 步';
    return (D.triggers[v.on]||v.on)+'  →  '+[v.say&&'气泡',v.track&&'动作',v.mark&&'标绘'].filter(Boolean).join(' + ');
  }
  function open(ctx) {
    const room=document.getElementById('battleRoom');
    const $=id=>room.querySelector('#'+id);
    const p=ctx.project;
    let stage=ctx.hit?.stage||ctx.lastStage||D.sheets(p())[0]?.id||p().flow.stages[0].id;
    let tab=ctx.hit?.kind||'marks',id=ctx.hit?.id||'',focus=-1,step=0,q='',zoom=1,pan=[0,0],all=true,gridOn=true;
    let dragging=null,alerts=[],notice,tree;
    const data=()=>D.bank(p(),stage);
    const item=()=>tab!=='chapter'&&data()&&get(data()[tab],id);
    const points=()=>ctx.maps[get(p().flow.stages,stage)?.map]||{};
    const pointIds=()=>Object.keys(points()).map(Number).sort((a,b)=>a-b);
    const targets=()=>Object.fromEntries(pointIds().map(n=>[n,pointTitle(n,points())]));
    const goalMap=()=>names(p().goals.hud.goals);
    const pages=()=>p().radio.hud.nodes.filter(n=>['line','choice','card'].includes(n.op));
    const phrases=()=>p().radio.hud.bubbles||[];
    const stageNames=()=>({...names(D.sheets(p())),...names(p().flow.stages)});
    const chapter=k=>{stage=k;zoom=1;pan=[0,0];jump('chapter')};
    const firstPoint=()=>pointIds()[0]??0;
    const role=()=>data().cast[0]?.id;
    const refs=()=>D.references(p(),tab,id,stage);
    const jump=(mode,key)=>{if(mode!==tab&&(mode==='chapter'||tab==='chapter')){zoom=1;pan=[0,0]}tab=mode;id=key||'';focus=-1;step=0;q='';render(true)};
    const fieldJump=(mode,key)=>{ctx.remember(stage);room.close();ctx.go(mode,key)};
    const say=msg=>{
      $('bFlash').textContent=msg;$('bFlash').hidden=false;
      clearTimeout(notice);notice=setTimeout(()=>{if($('bFlash'))$('bFlash').hidden=true},4200);
    };
    function change(fn,reset=false){
      ctx.checkpoint();
      fn();
      ctx.refresh();
      render(reset);
    }
    function overview(){
      const s=p().flow.stages.find(x=>x.id===stage);
      return '<div class="boardWhere"><b>战场编排</b><small>'+esc(p().flow.title)+'</small></div>'+
        '<select data-set="stage" aria-label="战役关卡">'+opts(stageNames(),stage)+'</select>'+
        btn('chapter','关卡设置',stage,tab==='chapter'?'levelOn':'')+'<small id="levelFile">'+esc(s?.map)+'</small>'+
        '<span class="bDirty">'+(ctx.dirty()?'● 未保存':'已载入')+'</span>'+
        btn('undo','↶','','bIcon','撤销')+btn('redo','↷','','bIcon','重做')+
        btn('save',ctx.inspection?'导出试读副本':'保存工程','','primary')+btn('exit','返回工坊');
    }
    function list(){
      if(tab==='chapter'){
        $('bList').innerHTML=p().flow.stages.map((v,i)=>[v,i]).filter(([v])=>[v.id,v.title].join(' ').toLowerCase().includes(q.trim().toLowerCase())).map(([v,i])=>
          '<button class="bItem'+(v.id===stage?' chosen':'')+'" data-act="chapter" data-val="'+esc(v.id)+'"><span class="bSym">'+(i+1)+'</span><span><b>'+esc(v.title)+'</b><small>'+esc(v.id)+'</small></span></button>').join('');
        return;
      }
      const b=data(),rows=b?.[tab]||[];
      const query=q.toLowerCase().trim();
      const issues=new Set(alerts.filter(e=>e.kind===tab&&!e.warn).map(e=>e.id));
      $('bList').innerHTML=rows.filter(v=>[v.id,v.title,info(tab,v),v.say,v.actor,v.key,v.track].join(' ').toLowerCase().includes(query))
        .map(v=>'<button class="bItem'+(v.id===id?' chosen':'')+'" data-act="select" data-val="'+esc(v.id)+'"><span class="bSym"'+
          (v.color?' style="background:'+color(v.color)+';color:#102e37"':'')+'>'+esc(tab==='events'?v.priority??4:markers[tab])+'</span><span><b>'+esc(v.title||v.id)+
          '</b><small>'+esc(info(tab,v))+'</small></span>'+(issues.has(v.id)?'<em>!</em>':'')+'</button>').join('')||aux('没有匹配项。');
    }
    function directory(){
      const b=data();
      $('bTabs').innerHTML=Object.keys(D.tabs).map(k=>btn('tab',D.tabs[k]+' '+(b?.[k].length||0),k,k===tab?'on':'')).join('');
      $('bSearch').value=q;$('bSearch').placeholder='查找'+(D.tabs[tab]||'关卡')+'或编号';
      $('bAdd').innerHTML=tab==='chapter'?btn('tab','返回标绘','marks'):b?btn('add','＋ 新建'+tmpl[tab],'','primary'):'';
      list();
    }
    function markForm(x){
      const control=x.triggerOnly?'trigger':x.goal?'goal':'manual';
      const controls={manual:'手动或事件控制',goal:'目标进行时显示',...(x.kind==='route'?{}:{trigger:'只做判定，不绘制'})};
      const listen=choice('显示条件','control',control,controls)+
        (control==='goal'?choice('关联目标','goal',x.goal,goalMap()):control==='manual'?check('进场时显示','initial',!!x.initial):'');
      const pick=x.points.map((v,i)=>'<div class="bStep'+(i===focus?' current':'')+'">'+btn('focus',String(i+1),i,'bNum','在图上替换这个路径点')+
        select('point:'+i,v,targets(),'第 '+(i+1)+' 个路径点')+
        (x.kind==='route'?btn('upPoint','↑',i,'bMini','上移')+btn('downPoint','↓',i,'bMini','下移')+btn('delPoint','×',i,'bMini','移除'):'')+'</div>').join('');
      return section('区域与路线',choice('几何类型','kind',x.kind,D.shapes)+(x.kind==='circle'?num('半径','radius',x.radius,1,24,'格'):'')+
        pick+(x.kind==='route'?'<div class="spread">'+btn('append',focus===-1?'点图追加路径点':'＋ 追加路径点','',focus===-1?'bOn':'')+btn('reverse','反转方向')+'</div>':'')+
        aux(x.kind==='box'?'选中序号，再点图上的路径点。两端为对角格，边界包含在内。':x.kind==='circle'?'点图上的路径点更换圆心。半径按地图格心计算。':'点路径点可连续加折线。选中序号后可替换该点。仅用于引导，单位移动由动作控制。'))+
        section('显示与触发',listen+(x.triggerOnly?'':grid(row('颜色','<input type="color" data-set="color" value="'+color(x.color)+'">'),num('不透明度','opacity',x.opacity??100,1,100,'%'))+
        check('动态边线与方向提示','animated',x.animated!==false)));
    }
    function actorForm(x){
      return section('登场方式',choice('绑定方式','selector',x.type?'find':'script',{find:'开局查找单位',script:'由关卡脚本绑定'})+
        (x.type?grid(ask('单位类型','type',x.type),num('同类序号','ordinal',x.ordinal??1,1,128))+
          check('仅查找主玩家的单位','human',!!x.human)+aux('开场按引擎查询顺序选第 N 个。关卡中途出生、归属变化或需要精准定位时，建议改用脚本。'):
          aux('用于援军、临时演员或需要指定的单位。传入单位句柄后才能执行动作。')+
          '<code class="bLua">tactics.bind{id="'+esc(x.id)+'", unit=unit}</code>'))+
        section('调度约定',aux('每位演员同时只接收一组动作。新组接管时，旧组剩余步骤会取消。完成动作不会移除单位。'));
    }
    function actionForm(x){
      const b=data(),cast=names(b.cast);
      const crew=x.actors.map((k,i)=>'<div class="bStep"><b>'+(i+1)+'</b>'+select('member:'+i,k,cast,'选择演员')+
        btn('delRole','×',i,'bMini','移出动作组')+'</div>').join('');
      const a=x.steps[step],key=k=>'step:'+k;
      const order=x.steps.map((v,i)=>'<button class="bOrder'+(i===step?' on':'')+'" data-act="step" data-val="'+i+'"><small>'+String(i+1).padStart(2,'0')+'</small>'+esc(D.ops[v.op])+
        '<span>'+esc(D.movement(v.op)?'P'+v.to:v.op==='wait'?v.frames+' 帧':v.target||v.key||v.dir||'')+'</span></button>').join('');
      let edit='';
      if(a){
        edit=choice('第 '+(step+1)+' 步','step:op',a.op,D.ops);
        if(D.movement(a.op))edit+=choice('目的地 · 可直接点图',key('to'),a.to,targets())+
          grid(choice('队形',key('form'),a.form||'point',D.forms),num('间距',key('spacing'),a.spacing??1,1,5,'格'))+
          grid(num('到达容差',key('range'),a.range??1,0,8,'格'),num('重试间隔',key('retry'),a.retry??90,0,900,'0 关闭'))+
          num('阻塞超时',key('timeout'),a.timeout??900,1,18000,seconds(a.timeout??900,p()))+
          '<div class="bSlots">'+D.formation(points()[a.to],a,x.actors.length).map((p,i)=>'<code title="'+esc(x.actors[i])+'">'+(i+1)+' · '+p.join(', ')+'</code>').join('')+'</div>'+
          aux(a.op==='retreat'?'向指定安全点下达普通移动命令，不自动寻找掩体。':'每位存活演员到达编队位置后进入下一步。');
        if(a.op==='wait')edit+=num('等待时长',key('frames'),a.frames,1,18000,seconds(a.frames,p()));
        if(a.op==='turn')edit+=num('机身朝向',key('dir'),a.dir,0,255,'0 – 255');
        if(a.op==='attack')edit+=choice('攻击目标',key('target'),a.target,names(b.cast.filter(v=>!x.actors.includes(v.id))));
        if(a.op==='signal')edit+=ask('信号名',key('key'),a.key)+aux('同时通知战场规则与剧本的「等信号」节点。');
        edit+='<div class="spread">'+btn('upStep','↑ 上移')+btn('downStep','↓ 下移')+btn('delStep','移除','','danger')+'</div>';
      }
      return section('演员顺序',crew+btn('addRole','＋ 添加演员'))+
        section('动作顺序',order+btn('addStep','＋ 在后方插入')+edit);
    }
    function eventForm(x){
      const b=data(),actors=names(b.cast),which=x.on;
      const options=triggerKeys(which);
      const origin=choice('事件来源','on',which,D.triggers);
      let filters='';
      if(D.sensors.includes(which)){
        filters=choice('观察演员','actor',x.actor,actors);
        if(which==='enter'||which==='leave')filters+=choice('判定区域','zone',x.zone,names(b.marks.filter(v=>v.kind!=='route')));
        if(which==='near')filters+=grid(choice('靠近谁','target',x.target,names(b.cast.filter(v=>v.id!==x.actor))),num('距离','range',x.range,1,48,'格'));
        if(which==='low')filters+=num('生命降至','percent',x.percent,1,99,'%');
      }else if(which==='signal')filters=ask('信号名','key',x.key);
      else if(which!=='start')filters=choice('触发对象','key',x.key,options);
      const speech=get(phrases(),x.say);
      const allowSpeaker=speech?.subject;
      const type=choice('战场气泡','say',x.say||'',{'':'不发言',...tableRows(phrases(),v=>(v.speaker||v.id)+' · '+short(v.text))});
      return section('触发条件',origin+filters+choice('只在此目标进行中','goal',x.goal||'',{'':'不限',...goalMap()})+
        (D.sensors.includes(which)?aux('每 5 逻辑帧采样。进入、离开、靠近和生命告急按条件变化触发。'):'')+
        (which==='cue'?aux('玩家跳过演出时不会执行此类附加响应。胜负和必要指令应由关卡脚本处理。'):'')+
        grid(num('延迟','delay',x.delay??0,0,18000,seconds(x.delay,p())),num('最多触发','times',x.times??1,1,99,'次'))+
        grid(num('冷却','cooldown',x.cooldown??0,0,18000,seconds(x.cooldown,p())),num('优先级','priority',x.priority??4,1,9,'9 最高')))+
        section('响应内容',type+(speech?'<button class="bQuote" data-act="bubble" data-val="'+esc(speech.id)+'">'+esc(speech.text)+' ↗</button>'+
          (allowSpeaker?choice('气泡跟随','speaker',x.speaker||'',{'':'使用原绑定',...actors}):'')+
          num('排队时限','ttl',x.ttl??120,1,1800,seconds(x.ttl??120,p())):'')+
          choice('执行动作','track',x.track||'',{'':'无',...names(b.tracks)})+
          choice('切换标绘','mark',x.mark||'',{'':'无',...names(unlinked(b))})+
          (x.mark?check('显示此标绘，取消为收起','show',x.show):''))+
          aux('优先级更高的对白可以打断当前发言。同级按顺序播放，超时丢弃。动作和标绘不会等待对白播完。');
    }
    function triggerKeys(on){
      if(D.goals.includes(on))return goalMap();
      if(D.ends.includes(on))return names(data().tracks);
      if(on==='page')return tableRows(pages(),n=>n.id+' · '+short(Story.short(n)));
      if(on==='cue')return Object.fromEntries(p().radio.hud.nodes.filter(n=>n.op==='cue').map(n=>[n.name,Story.cueNames[n.name]||n.name]));
      return {};
    }
    function chapterForm(){
      const a=p().flow.stages,ix=a.findIndex(v=>v.id===stage);
      if(ix<0)return aux('这项编排尚未在战役表中登记。');
      const x=a[ix],s=get(D.sheets(p()),stage);
      const ways=Object.keys(ctx.maps).sort().map(k=>[k,k.slice(8)+'  ·  '+Object.keys(ctx.maps[k]).length+' 点']);
      if(!ways.some(([key])=>key===x.map))ways.push([x.map,x.map]);
      const entries={'':'跟随剧本起点',...tableRows(p().radio.hud.nodes,n=>n.id+' · '+short(Story.short(n)))};
      const depends=D.dependencies(p(),x);
      return section('第 '+(ix+1)+' 关 · '+a.length+' 关',ask('关卡名','level:title',x.title,80)+
        choice('地图','level:map',x.map,Object.fromEntries(ways))+
        ask('战役目标','level:objective',x.objective,160)+
        row('简报','<textarea data-set="level:briefing" maxlength="1024" rows="3">'+esc(x.briefing)+'</textarea>')+
        choice('本关开场节点','entry',s.entry||'',entries)+
        btn('page','查看开场对白 ↗',s.entry||p().radio.hud.start)+
        grid(num('关卡奖励','level:reward',x.reward||0,0,1000000),check('教学关','level:tutorial',!!x.tutorial)))+
        section('解锁条件',choice('开放方式','lock',x.requires===undefined?'linear':x.requires.length?'after':'free',{
          linear:ix?'通过上一关':'第一关直接开放',free:'直接开放',...(ix?{after:'完成指定关卡'}:{})})+
          (x.requires?.length?a.slice(0,ix).map((s,i)=>check((i+1)+' · '+s.title,'depends:'+i,depends.includes(s.id))).join(''):'')+
          aux('可同时要求通过多关。所有前置关卡都须在本关之前。'))+
        section('扩展战役',btn('clone','＋ 复制为后续关卡','','primary')+
          (ix>0?btn('removeStage','移除此关','','danger'):'')+
          aux('复制标绘、演员、动作和事件。剧本、目标和气泡为战役共用。换地图后需检查路径点、演员与关卡脚本，地图文件不会被修改。')+
          aux('战场配置 '+(D.size(p())/1024).toFixed(1)+' / 256 KiB'));
    }
    function chain(){
      const a=p().flow.stages,x=get(a,stage);
      if(!x)return '';
      const next=a.filter(v=>D.dependencies(p(),v).includes(stage));
      return '<div class="spread"><b>'+esc(x.title)+'</b><small>'+esc(x.id)+'</small></div>'+
        '<div class="bLinks">'+D.dependencies(p(),x).map(k=>btn('chapter','← '+(get(a,k)?.title||k),k)).join('')+
        next.map(v=>btn('chapter',v.title+' →',v.id)).join('')+(next.length?'':aux('此关没有后续解锁项。'))+'</div>';
    }
    function form(){
      const x=item(),b=data();
      if(!b)return section('添加本关编排',aux('可复制已有章节的配置。关卡之间的调整相互独立，复制后请重新检查地图路径点。')+
        choice('复制来源','copyFrom','',{'':'空白编排',...names(D.sheets(p()))})+btn('create','建立关卡编排','','primary'));
      if(tab==='chapter')return chapterForm();
      if(!x)return section('开始制作',aux('本关还没有'+tmpl[tab]+'。')+btn('add','＋ 新建'+tmpl[tab],'','primary'));
      const pinned=D.required(p(),stage,tab,x.id,ctx.scripted);
      const ids='<div class="bIdentity"><code>'+esc(x.id)+'</code>'+(pinned?'<small>脚本引用</small>':btn('rename','改编号'))+'</div>';
      const body={marks:markForm,cast:actorForm,tracks:actionForm,events:eventForm}[tab];
      return section(tmpl[tab]+'属性',ids+ask('名称','title',x.title||''))+body(x)+
        '<div class="bTools">'+btn('copy','复制')+btn('up','上移')+btn('down','下移')+(pinned?'':btn('delete','删除','','danger'))+'</div>';
    }
    function explain(){
      const x=item(),b=data();
      const here=alerts.filter(m=>m.kind===tab&&m.id===id);
      const list=(here.length?here:alerts).slice(0,3);
      $('bAlerts').innerHTML=list.map(v=>btn('issue',v.message,alerts.indexOf(v),'bWarn'+(v.warn?' soft':''))).join('');
      if(tab==='chapter'){$('bRefs').innerHTML=chain();return}
      if(!b||!x){$('bRefs').innerHTML=aux('先从左侧选择一项。');return}
      const items=refs().map(v=>[v.tab,v.id,'引用者']);
      if(tab==='events'){
        for(const k of ['actor','speaker','target'])if(x[k])items.push(['cast',x[k],'演员']);
        if(x.track)items.push(['tracks',x.track,'执行']);
        if(x.mark)items.push(['marks',x.mark,'切换']);
        if(x.zone)items.push(['marks',x.zone,'区域']);
        if(x.say)items.push(['bubbles',x.say,'气泡']);
        if(x.on==='page')items.push(['nodes',x.key,'对白']);
        if(D.goals.includes(x.on))items.push(['goals',x.key,'任务']);
        if(D.ends.includes(x.on))items.push(['tracks',x.key,'触发']);
      }
      if(tab==='tracks')for(const k of x.actors)items.push(['cast',k,'演员']);
      if(x.goal)items.push(['goals',x.goal,'任务']);
      const linked=items.filter(([k,v])=>get(b[k]||({nodes:pages(),bubbles:phrases(),goals:p().goals.hud.goals})[k]||[],v));
      const title='<div class="spread"><b>'+esc(x.title||x.id)+'</b><small>'+esc(info(tab,x))+'</small></div>';
      $('bRefs').innerHTML=title+(linked.length?'<div class="bLinks">'+linked.map(([k,v,t])=>{
        const target=get(b[k]||[],v);
        return btn('ref',t+' · '+(target?.title||v)+' ↗',k+':'+v,'',v);
      }).join('')+'</div>':aux('无配置引用。还可以从关卡脚本按编号调用。'));
    }
    const showGraph=()=>tab==='chapter'&&(tree??p().flow.stages.length>1);
    function drawChapters(svg,locate){
      const {nodes,edges,depth,width}=D.chapterGraph(p());
      const active=nodes.find(n=>n.stage.id===stage)||nodes[0];
      const near=new Set(),next=new Set(),compact=edges.length>384;
      for(const {from,to} of edges){
        if(from===active)next.add(to);
        if(to===active)near.add(from);
      }
      const cx=width<=3?0:active.column,cy=depth<=3?(depth-1)/2:Math.max(1,Math.min(depth-2,active.level));
      const px=n=>288*(n.column-cx),py=n=>182*(n.level-cy);
      if(locate){zoom=1;pan=[-px(active),-py(active)]}
      $('bZoom').textContent=Math.round(zoom*100)+'%';
      $('bCount').textContent=nodes.length+' 关 · '+edges.length+' 条关联';
      $('bHint').textContent=compact?'仅绘制本关连线，点击关卡查看其前后关系':'点击关卡切换，拖动平移，滚轮缩放';
      const inks={current:'#ffda86',before:'#79e5d2',after:'#95c6ff',other:'#719199',error:'#ffb8a3'};
      const role=n=>n.invalid?'error':n===active?'current':near.has(n)?'before':next.has(n)?'after':'other';
      const labels={current:'当前关卡',before:'前置关卡',after:'后续关卡',other:'',error:'检查前置'};
      const def='<defs><pattern id="bDots" width="24" height="24" patternUnits="userSpaceOnUse"><circle cx="1" cy="1" r="1.2" fill="#7dbebd" opacity=".16"/></pattern>'+
        Object.entries(inks).map(([name,ink])=>'<marker id="ch_'+name+'" viewBox="0 0 12 12" refX="10" refY="6" markerUnits="userSpaceOnUse" markerWidth="13" markerHeight="13" orient="auto"><path d="M1 1L11 6L1 11Z" fill="'+ink+'"/></marker>').join('')+'</defs>';
      const links=edges.filter(e=>!compact||e.from===active||e.to===active).map(({from,to})=>{
        const kind=from===active?'after':to===active?'before':'other';
        const x=px(from),y=py(from)+59,u=px(to),v=py(to)-62;
        let path='M'+x+' '+y;
        if(to.level===from.level+1)path+=' C'+x+' '+(y+37)+' '+u+' '+(v-37)+' '+u+' '+v;
        else{
          // Leave room for intervening rows. Use a side lane for skipped levels.
          const side=from.column+to.column>=0?1:-1;
          const lane=288*(side*width/2-cx);
          path+=' V'+(y+21)+' H'+lane+' V'+(v-21)+' H'+u+' V'+v;
        }
        return '<path class="bEdge" d="'+path+'" fill="none" stroke="'+inks[kind]+'" stroke-linejoin="round" stroke-width="'+(kind==='other'?2:3)+'" opacity="'+(kind==='other'?0.55:1)+'" marker-end="url(#ch_'+kind+')"/>';
      });
      const cut=(value,max)=>{
        const arr=Array.from(String(value??''));
        return arr.length<=max?arr.join(''):arr.slice(0,max-1).join('')+'…';
      };
      const cards=nodes.map(n=>{
        const s=n.stage,kind=role(n),ink=inks[kind],sel=n===active;
        const name=s.title||s.id,map=String(s.map||'').split('/').pop(),title='第 '+(n.index+1)+' 关 · '+name;
        const state=n.invalid?'条件错误':n.count?'需完成 '+n.count+' 关':'直接开放';
        const x=px(n),y=py(n);
        return '<g role="button" class="bChapter" tabindex="0" data-act="chapter" data-val="'+esc(s.id)+'" aria-label="'+esc(title+' · '+state)+'" aria-pressed="'+sel+'" transform="translate('+x+' '+y+')">'+
          '<title>'+esc(title+' · '+map+' · '+s.id)+'</title>'+
          '<rect x="-122" y="-59" width="244" height="118" rx="13" stroke="'+ink+'" fill="'+(sel?'#343b37':'#14343f')+'" stroke-width="'+(sel?3:1.7)+'"/>'+
          '<text x="-103" y="-31" fill="'+ink+'" font-size="16" font-weight="700">'+String(n.index+1).padStart(2,'0')+(labels[kind]?'   ·   '+labels[kind]:'')+'</text>'+
          '<text x="103" y="-31" fill="#c6d9df" text-anchor="end" font-size="15">'+state+'</text>'+
          '<text x="-103" y="5" fill="#f7fafa" font-size="20" font-weight="700">'+esc(cut(name,10))+'</text>'+
          '<text x="-103" y="36" fill="#adcbd2" font-family="var(--mono)" font-size="16">'+esc(cut(map,20))+'</text></g>';
      });
      svg.innerHTML=def+'<rect width="900" height="580" fill="url(#bDots)"/><g transform="translate('+(450+pan[0])+' '+(290+pan[1])+') scale('+zoom+')">'+links.join('')+cards.join('')+'</g>';
    }
    function paint(fit=false){
      if(showGraph())return drawChapters($('bChart'),fit);
      const b=data(),x=item(),pts=points(),svg=$('bChart');
      const keys=pointIds(),width=900,height=580;
      const raw=([x,y])=>[x-y,(x+y)/2],positions=keys.map(k=>raw(pts[k]));
      const toDraw=new Set();
      if(tab==='marks'&&x)toDraw.add(x.id);
      if(tab==='events'&&x){toDraw.add(x.zone);toDraw.add(x.mark)}
      const activeTrack=tab==='tracks'?x:tab==='events'&&x&&get(b.tracks,x.track);
      const path=activeTrack?activeTrack.steps.filter(a=>D.movement(a.op)).map(a=>a.to):[];
      const marks=(b?.marks||[]).filter(g=>all||toDraw.has(g.id));
      const selectedStep=tab==='tracks'&&x?.steps?.[step];
      const spots=D.formation(pts[selectedStep?.to],selectedStep,x?.actors?.length||0);
      const bounds=path.filter(k=>pts[k]).map(k=>raw(pts[k])).concat(spots.map(raw));
      const corners=g=>{
        const a=pts[g.points[0]],z=pts[g.points[1]];
        const u=Math.min(a[0],z[0])-.5,v=Math.min(a[1],z[1])-.5,w=Math.max(a[0],z[0])+.5,h=Math.max(a[1],z[1])+.5;
        return [[u,v],[u,h],[w,h],[w,v]];
      };
      for(const g of marks){
        let frame=g.points.filter(k=>pts[k]).map(k=>raw(pts[k]));
        if(g.kind==='circle'&&frame.length){
          const [x,y]=frame[0],r=Math.max(0,Number(g.radius)||0)*Math.SQRT2;
          frame=[[x-r,y-r/2],[x+r,y+r/2]];
        }else if(g.kind==='box'&&frame.length===2)frame=corners(g).map(raw);
        positions.push(...frame);
        if(toDraw.has(g.id))bounds.push(...frame);
      }
      positions.push(...bounds);
      const help=tab==='marks'&&x?(x.kind==='route'&&focus<0?'点击路径点追加路线':'点击路径点设置第 '+(Math.max(0,focus)+1)+' 个位置'):
        (tab==='tracks'&&x&&D.movement(x.steps[step]?.op)?'点击路径点设置第 '+(step+1)+' 步目的地':'拖动平移，滚轮缩放');
      $('bHint').textContent=help;
      $('bCount').textContent=keys.length+' 个路径点';
      if(!keys.length){svg.innerHTML='<text x="450" y="292" text-anchor="middle" fill="#a8c5c8" font-size="20">未读取地图路径点</text>';return}
      const min=axis=>positions.reduce((a,r)=>Math.min(a,r[axis]),Infinity);
      const max=axis=>positions.reduce((a,r)=>Math.max(a,r[axis]),-Infinity);
      const origin=[0,1].map(k=>(min(k)+max(k))/2);
      const base=Math.min((width-128)/Math.max(1,max(0)-min(0)),(height-115)/Math.max(1,max(1)-min(1)));
      if(fit){
        if(!bounds.length){say('当前选择没有关联的区域、路线或移动目的地。');return}
        const axes=[0,1].map(i=>bounds.map(pair=>pair[i]));
        const span=axes.map(a=>Math.max(...a)-Math.min(...a));
        zoom=Math.min(4,650/(span[0]*base+20),382/(span[1]*base+20));
        pan=axes.map((a,i)=>(origin[i]-Math.min(...a)-span[i]/2)*base*zoom);
      }
      $('bZoom').textContent=Math.round(zoom*100)+'%';
      const scale=base*zoom;
      const project=pair=>raw(pair).map((c,i)=>Math.round(((c-origin[i])*scale+[width/2,height/2][i]+pan[i])*10)/10);
      const at=k=>pts[k]&&project(pts[k]);
      const xy=pair=>pair.join(',');
      const defs='<defs><pattern id="bGrid" width="'+(4*scale)+'" height="'+(2*scale)+'" x="'+project(pts[keys[0]])[0]+'" y="'+project(pts[keys[0]])[1]+'" patternUnits="userSpaceOnUse"><path d="M0 0L'+(4*scale)+' '+(2*scale)+'M0 '+(2*scale)+'L'+(4*scale)+' 0" fill="none" stroke="#639497" stroke-opacity=".22" stroke-width="1"/></pattern></defs>';
      const drawRoute=(nodes,ink)=>{
        let parts='';
        for(let i=1;i<nodes.length;i++){
          const a=at(nodes[i-1]),c=at(nodes[i]);
          if(!a||!c)continue;
          const dx=c[0]-a[0],dy=c[1]-a[1],angle=Math.atan2(dy,dx)*180/Math.PI;
          parts+='<path d="M'+xy(a)+' L'+xy(c)+'" stroke="'+ink+'" stroke-width="4" stroke-linecap="round" fill="none"/>';
          const count=Math.min(24,Math.floor(Math.hypot(dx,dy)/42));
          for(let j=1;j<=count;j++){
            const f=j/(count+1);
            parts+='<path transform="translate('+(a[0]+dx*f)+' '+(a[1]+dy*f)+') rotate('+angle+')" d="M-5 -7L4 0L-5 7" stroke="'+ink+'" stroke-width="3.5" fill="none"/>';
          }
        }
        return parts;
      };
      const shape=g=>{
        const on=toDraw.has(g.id),c=color(g.color),a=at(g.points[0]),z=at(g.points[1]);
        if(!a)return '';
        let line='';
        if(g.kind==='circle'){
          const r=(Number(g.radius)||1)*scale*Math.SQRT2;
          line='<ellipse cx="'+a[0]+'" cy="'+a[1]+'" rx="'+Math.abs(r)+'" ry="'+Math.abs(r/2)+'"/>';
        }else if(g.kind==='box'&&z){
          line='<polygon points="'+corners(g).map(t=>xy(project(t))).join(' ')+'"/>';
        }else if(g.kind==='route')line=drawRoute(g.points,c);
        return '<g stroke="'+c+'" fill="'+c+'" fill-opacity="'+(g.triggerOnly?'.035':'.13')+'" stroke-width="'+(on?3.6:2)+'" stroke-dasharray="'+
          (g.triggerOnly?'4 8':g.kind==='route'?'none':'12 5')+'" opacity="'+(on?1:.36)*Math.min(1,(Number(g.opacity)||100)/100)+'">'+line+'</g>';
      };
      const primary=tab==='marks'&&x?x.points:path;
      const selected=tab==='marks'?primary[focus]:activeTrack?.steps?.[step]?.to;
      const labels=[];
      const drawPoint=k=>{
        const [x,y]=at(k),chosen=primary.includes(k),center=k===selected;
        if(x< -17||x>width+17||y< -17||y>height+17)return '';
        const labelsOn=chosen||gridOn;
        const ink=center?'#ffffff':chosen?'#ffdb87':'#a4d2d6';
        const pos=labelsOn&&[[9,-9],[8,20],[-25,-8],[-26,20]].find(([u,v])=>!labels.some(([a,b])=>Math.abs(x+u-a)<23&&Math.abs(y+v-b)<17));
        if(pos)labels.push([x+pos[0],y+pos[1]]);
        return '<g transform="translate('+x+' '+y+')"><g tabindex="0" role="button" aria-label="'+esc(pointTitle(k,pts))+'" data-act="pin" data-val="'+k+'" class="bPin">'+
          '<title>'+esc(pointTitle(k,pts))+'</title><circle r="11" fill="transparent"/><circle r="'+(chosen?7:4.7)+'" fill="'+(chosen?ink:'#113740')+'" stroke="'+ink+'" stroke-width="2"/>'+
          (center?'<circle r="13" fill="none" stroke="#fff" stroke-width="1.7"/>':'')+
          '</g>'+(pos?'<text class="bPinText" x="'+pos[0]+'" y="'+pos[1]+'" fill="'+ink+'">'+k+'</text>':'')+'</g>';
      };
      const chosen=keys.filter(k=>primary.includes(k)).map(drawPoint).join('');
      const ghosts=spots.map((spot,index)=>{
        if((selectedStep.form==='point'||!selectedStep.form)||spot.every((n,i)=>n===pts[selectedStep.to][i]))return '';
        const [x,y]=project(spot),d=scale*.43;
        return '<polygon points="'+[[x,y-d],[x+2*d,y],[x,y+d],[x-2*d,y]].map(xy).join(' ')+
          '" fill="#adc1ff" fill-opacity=".34" stroke="#e0e9ff" stroke-width="1.5" pointer-events="none"/>';
      }).join('');
      svg.innerHTML=defs+'<rect width="900" height="580" fill="url(#bGrid)"/>'+
        marks.filter(g=>!toDraw.has(g.id)).map(shape).join('')+marks.filter(g=>toDraw.has(g.id)).map(shape).join('')+
        drawRoute(path,'#B5C4FF')+ghosts+keys.filter(k=>!primary.includes(k)).map(drawPoint).join('')+chosen;
    }
    function render(reset=false){
      if(!Story.own(stageNames(),stage)){stage=p().flow.stages[0].id;pan=[0,0];zoom=1}
      const b=data(),rows=b?.[tab]||[];
      if(!get(rows,id))id=rows[0]?.id||'';
      const v=item();
      if(tab==='tracks'&&v)step=Math.min(step,Math.max(0,v.steps.length-1));
      if(tab==='marks'&&v&&focus>=v.points.length)focus=-1;
      alerts=D.lint(p(),{maps:ctx.maps,scripted:ctx.scripted});
      const y=$('bRight').scrollTop;
      $('bHead').innerHTML=overview();
      $('bRight').innerHTML=form();
      $('bRight').scrollTop=reset?0:y;
      const graph=showGraph();
      $('bMapTitle').textContent=graph?'解锁关系图':'路径点示意图';
      $('bChart').setAttribute('aria-label',graph?'关卡解锁关系图':'地图路径点与标绘');
      $('bMapNote').textContent=graph?'箭头由上至下 · 全部前置都要完成':'等距投影 · 不含地形高度';
      $('bMapTools').innerHTML=(tab==='chapter'?btn('view',graph?'查看地图':'解锁关系图'):'')+
        (graph?'':check('全部标绘','all',all)+check('路径点号','grid',gridOn))+
        btn('less','−','','','缩小')+'<code id="bZoom"></code>'+btn('more','＋','','','放大')+btn('home','复位')+btn('locate','定位');
      directory();paint();explain();history();
      if(reset)$('bList').querySelector('.chosen')?.scrollIntoView({block:'nearest'});
    }
    function history(){
      const [undo,redo]=ctx.history();
      room.querySelector('[data-act="undo"]').disabled=!undo;
      room.querySelector('[data-act="redo"]').disabled=!redo;
      room.querySelector('.bDirty').textContent=ctx.dirty()?'● 未保存':'已载入';
    }
    const move=(a,i,j)=>{if(j>=0&&j<a.length)[a[i],a[j]]=[a[j],a[i]]};
    const suggest=(kind,b)=>{
      if(kind==='marks')return {kind:'circle',points:[firstPoint()],radius:3,color:'#69E6D2',initial:true};
      if(kind==='cast')return {};
      if(kind==='tracks')return {actors:role()?[role()]:[],steps:[{op:'move',to:firstPoint()}]};
      const fallback=unlinked(b)[0];
      return {on:'start',...(phrases().length?{say:phrases()[0].id}:fallback?{mark:fallback.id,show:true}:{})};
    };
    const defaultOp=(op,x)=>{
      if(D.movement(op))return {op,to:firstPoint()};
      if(op==='turn')return {op,dir:64};
      if(op==='attack')return {op,target:data().cast.find(v=>!x.actors.includes(v.id))?.id||''};
      if(op==='wait')return {op,frames:60};
      if(op==='signal')return {op,key:'ready'};
      return {op};
    };
    function resetTrigger(x,on){
      for(const k of ['key','actor','target','zone','range','percent'])delete x[k];
      x.on=on;
      if(D.sensors.includes(on)){
        x.actor=role()||'';
        if(['enter','leave'].includes(on))x.zone=data().marks.find(g=>g.kind!=='route')?.id||'';
        if(on==='near'){x.range=4;x.target=data().cast[1]?.id||''}
        if(on==='low')x.percent=30;
      }else if(on==='signal')x.key='ready';
      else if(on!=='start')x.key=Object.keys(triggerKeys(on))[0]||'';
    }
    function setValue(k,v){
      const x=item(),b=data();
      const [op,key]=k.split(':');
      if(op==='level'){
        get(p().flow.stages,stage)[key]=v;
        if(key==='title')get(D.sheets(p()),stage).title=v;
        if(key==='map'){pan=[0,0];zoom=1}
        return;
      }
      if(k==='entry'){const s=get(D.sheets(p()),stage);if(v)s.entry=v;else delete s.entry;return}
      if(k==='lock'){
        const a=p().flow.stages,s=get(a,stage);
        if(v==='linear')delete s.requires;
        else s.requires=v==='free'?[]:[a[a.indexOf(s)-1].id];
        return;
      }
      if(op==='depends'){
        const a=p().flow.stages,s=get(a,stage),req=new Set(s.requires);
        if(v)req.add(a[Number(key)].id);else req.delete(a[Number(key)].id);
        s.requires=a.map(z=>z.id).filter(t=>req.has(t));
        return;
      }
      if(op==='member'){x.actors[Number(key)]=v;return}
      if(op==='point'){x.points[Number(key)]=Number(v);return}
      if(op==='step'){
        if(key==='op')x.steps[step]=defaultOp(v,x);
        else x.steps[step][key]=key==='to'?Number(v):v;
        return;
      }
      switch(k){
        case 'kind':
          x.kind=v;
          if(v==='circle'){x.radius=3;x.points=[x.points[0]??firstPoint()]}
          else{
            delete x.radius;
            if(!x.points.length)x.points.push(firstPoint());
            if(x.points.length<2)x.points.push(pointIds().find(i=>i!==x.points[0])??0);
            if(v==='box')x.points.length=2;
            if(v==='route')delete x.triggerOnly;
          }
          focus=-1;break;
        case 'control':
          delete x.triggerOnly;delete x.goal;delete x.initial;
          if(v==='trigger')x.triggerOnly=true;
          if(v==='goal')x.goal=p().goals.hud.goals[0].id;
          if(v==='manual')x.initial=true;
          break;
        case 'selector':
          if(v==='script'){delete x.type;delete x.ordinal;delete x.human}
          else{x.type='E1';x.human=true;x.ordinal=1}
          break;
        case 'on':resetTrigger(x,v);break;
        case 'actor':
          x.actor=v;
          if(x.on==='near'&&x.target===v)x.target=b.cast.find(a=>a.id!==v)?.id||'';
          break;
        case 'mark':
          if(v){x.mark=v;x.show=true}else{delete x.mark;delete x.show}
          break;
        case 'say':
          if(v)x.say=v;
          else delete x.say;
          if(!get(phrases(),v)?.subject)delete x.speaker;
          break;
        case 'speaker':case 'goal':case 'track':
          if(v)x[k]=v;else delete x[k];break;
        default:x[k]=v;
      }
    }
    function handle(e){
      const el=e.target,k=el.dataset.set;
      if(!k||k==='copyFrom')return;
      const live=(el.tagName==='INPUT'&&el.type!=='checkbox')||el.tagName==='TEXTAREA';
      if(live!==(e.type==='input'))return;
      const v=el.type==='checkbox'?el.checked:el.type==='number'?Number(el.value):el.value;
      if(k==='stage'){stage=v;zoom=1;pan=[0,0];jump(tab==='chapter'?'chapter':'marks');return}
      if(k==='all'||k==='grid'){if(k==='all')all=v;else gridOn=v;paint();return}
      if(!live){change(()=>setValue(k,v));return}
      ctx.checkpoint(el);
      setValue(k,v);
      ctx.refresh();alerts=D.lint(p(),{maps:ctx.maps,scripted:ctx.scripted});list();explain();history();
      if(tab==='marks'||tab==='chapter')paint();
      if(el.type==='number'&&el.closest('label')?.querySelector('small')?.textContent.endsWith('秒'))
        el.closest('label').querySelector('small').textContent=seconds(v,p());
    }
    function pin(n){
      const x=item();
      if(!x)return;
      if(tab==='marks'){
        if(x.kind==='route'&&focus===-1){
          if(x.points.length>=16){say('一条路线最多 16 个路径点。');return}
          if(x.points.at(-1)===n){say('请选择不同的下一点。');return}
          change(()=>x.points.push(n));
        }else change(()=>{
          const i=Math.max(0,focus);x.points[i]=n;
          focus=x.kind==='box'?1-i:x.kind==='route'?-1:0;
        });
      }else if(tab==='tracks'&&D.movement(x.steps[step]?.op)){
        change(()=>{x.steps[step].to=n});
      }else say(pointTitle(n,points()));
    }
    function magnify(factor,at=[450,290]){
      const next=Math.max(.55,Math.min(6,zoom*factor));
      pan=pan.map((v,i)=>v+(v+[450,290][i]-at[i])*(next/zoom-1));
      zoom=next;paint();
    }
    function act(op,v){
      const b=data(),rows=b?.[tab],x=item(),i=Number(v),which=rows?.indexOf(x);
      switch(op){
        case 'chapter':chapter(v);return;
        case 'view':tree=!showGraph();zoom=1;pan=[0,0];render();return;
        case 'page':if(get(p().radio.hud.nodes,v))fieldJump('nodes',v);return;
        case 'clone':{
          const to=prompt('新关卡编号，建议使用小写英文和数字。',Story.unique(p().flow.stages.map(x=>x.id),'stage'));
          if(to){change(()=>D.cloneStage(p(),stage,to));chapter(to)}
          return;
        }
        case 'removeStage':
          if(confirm('移除本关和对应战场配置？地图、剧本、气泡和其他关卡文件都会保留。')){
            change(()=>D.removeStage(p(),stage));chapter(p().flow.stages[0].id);
          }
          return;
        case 'exit':room.close();return;
        case 'save':room.close();ctx.save();return;
        case 'undo':case 'redo':ctx.restore(op==='redo');render();return;
        case 'tab':jump(v);return;
        case 'select':jump(tab,v);return;
        case 'ref':{
          const [mode,target]=v.split(':');
          if(Story.own(D.tabs,mode))jump(mode,target);
          else fieldJump(mode,target);
          return;
        }
        case 'bubble':fieldJump('bubbles',v);return;
        case 'issue':{
          const m=alerts[i];stage=m.stage;jump(m.kind,m.id);return;
        }
        case 'less':magnify(.8);return;
        case 'more':magnify(1.25);return;
        case 'home':zoom=1;pan=[0,0];paint();return;
        case 'locate':paint(true);return;
        case 'create':{
          const from=room.querySelector('[data-set="copyFrom"]').value;
          change(()=>D.addStage(p(),stage,from),true);return;
        }
        case 'pin':pin(i);return;
        case 'add':case 'copy':{
          if(rows.length>=D.caps[tab]){say('已达本关数量上限。');return}
          const copy=op==='copy';
          const prefix={marks:'mark',cast:'actor',tracks:'act',events:'event'}[tab];
          const next=Story.unique(rows.map(r=>r.id),prefix);
          const value=copy?Story.clone(x):suggest(tab,b);
          value.id=next;value.title=copy?short(x.title||x.id)+' · 副本':'新'+tmpl[tab];
          if(copy&&tab==='cast'){delete value.type;delete value.human;delete value.ordinal}
          change(()=>{rows.splice(copy?which+1:rows.length,0,value);id=next;focus=-1;step=0;q=''},true);
          return;
        }
        case 'rename':{
          if(D.required(p(),stage,tab,x.id,ctx.scripted))return;
          const to=prompt('同步修改本关的配置引用。Lua 中的直接引用需要另行修改。',x.id);
          if(to&&to!==id){
            if(!Story.key(to)||get(rows,to)){say('编号无效或已有同名项。');return}
            change(()=>{D.rename(p(),tab,id,to,stage,ctx.scripted);id=to});
          }
          return;
        }
        case 'delete':{
          if(D.required(p(),stage,tab,id))return;
          const edge=refs()[0];
          if(edge){say('请先修改引用此项的'+D.tabs[edge.tab]+' '+edge.id);return}
          if(confirm('删除「'+(x.title||id)+'」？请确认外部脚本没有引用它。'))change(()=>{rows.splice(which,1);id=rows[which]?.id||rows.at(-1)?.id||'';step=0;focus=-1},true);
          return;
        }
        case 'up':case 'down':change(()=>move(rows,which,which+(op==='up'?-1:1)));return;
        case 'focus':focus=i;render();return;
        case 'append':focus=-1;render();return;
        case 'reverse':change(()=>{x.points.reverse();focus=-1});return;
        case 'upPoint':case 'downPoint':change(()=>move(x.points,i,i+(op==='upPoint'?-1:1)));return;
        case 'delPoint':
          if(x.points.length<=2){say('一条路线至少保留两个点。');return}
          change(()=>{x.points.splice(i,1);focus=-1});return;
        case 'addRole':{
          const next=b.cast.find(a=>!x.actors.includes(a.id));
          if(x.actors.length===8||!next){say('请先增加其他演员，每组最多 8 人。');return}
          change(()=>x.actors.push(next.id));return;
        }
        case 'delRole':change(()=>x.actors.splice(i,1));return;
        case 'step':step=i;render();return;
        case 'addStep':
          if(x.steps.length>=32){say('每组动作最多 32 步。');return}
          change(()=>{step=Math.min(x.steps.length,step+1);x.steps.splice(step,0,defaultOp('wait',x))});return;
        case 'delStep':
          if(x.steps.length===1){say('每组需要至少一步。');return}
          change(()=>x.steps.splice(step,1));return;
        case 'upStep':case 'downStep':{
          const next=step+(op==='upStep'?-1:1);
          if(next<0||next>=x.steps.length)return;
          change(()=>{move(x.steps,step,next);step=next});
        }
      }
    }
    room.innerHTML='<div id="bHead"></div><div id="bDesk">'+
      '<div id="bLeft"><div id="bTabs"></div><input id="bSearch" type="search" aria-label="筛选战场编排"><div id="bList"></div><div id="bAdd"></div></div>'+
      '<div id="bMiddle"><div id="bMap"><div class="bMapTop"><b id="bMapTitle">路径点示意图</b><span id="bCount"></span><div id="bMapTools"></div></div>'+
      '<svg id="bChart" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 900 580" aria-label="地图路径点与标绘"></svg>'+
      '<div class="bFoot"><span id="bHint"></span><small id="bMapNote">等距投影 · 不含地形高度</small></div></div>'+
      '<div id="bRefs"></div><div id="bAlerts"></div></div><div id="bRight"></div></div>'+
      '<div role="status" id="bFlash" hidden></div>';
    $('bSearch').oninput=e=>{q=e.target.value;list()};
    room.oninput=handle;room.onchange=handle;
    room.onclick=e=>{
      const el=e.target.closest('[data-act]');
      if(el&&!el.disabled)try{act(el.dataset.act,el.dataset.val)}catch(err){if(err instanceof TypeError)throw err;say(err.message)}
    };
    const keys=e=>{
      if(!room.open)return;
      if((e.key==='Enter'||e.key===' ')&&e.target.classList.contains('bPin')){e.preventDefault();pin(Number(e.target.dataset.val));return}
      if((e.key==='Enter'||e.key===' ')&&e.target.classList.contains('bChapter')){
        e.preventDefault();chapter(e.target.dataset.val);
        $('bChart').querySelector('[aria-pressed="true"]')?.focus({preventScroll:true});return;
      }
      if(!(e.ctrlKey||e.metaKey))return;
      const k=e.key.toLowerCase();
      if(!['s','z','y'].includes(k))return;
      e.preventDefault();
      act(k==='s'?'save':k==='y'||e.shiftKey?'redo':'undo');
    };
    const chart=$('bChart');
    const cursor=e=>{
      const p=new DOMPoint(e.clientX,e.clientY).matrixTransform(chart.getScreenCTM().inverse());
      return [p.x,p.y];
    };
    chart.onpointerdown=e=>{
      if(e.button!==0||e.target.closest('.bPin,.bChapter'))return;
      dragging=cursor(e).map((x,i)=>x-pan[i]);
      chart.setPointerCapture(e.pointerId);
    };
    chart.onpointermove=e=>{
      if(dragging){pan=cursor(e).map((x,i)=>x-dragging[i]);paint()}
    };
    chart.onpointerup=chart.onpointercancel=chart.onlostpointercapture=()=>{dragging=null};
    chart.onwheel=e=>{e.preventDefault();magnify(e.deltaY<0?1.14:1/1.14,cursor(e))};
    document.addEventListener("keydown",keys);
    room.onclose=()=>{document.removeEventListener("keydown",keys);clearTimeout(notice);ctx.remember(stage);ctx.back()};
    render(true);
    if(!room.open)room.showModal();
    $('bList').querySelector('.chosen')?.scrollIntoView({block:'nearest'});
  }
  return {open};
})();
