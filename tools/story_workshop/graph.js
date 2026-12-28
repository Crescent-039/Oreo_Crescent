// The overview works on the author's graph. It never executes game events.
// Build a compact DAG for placement, but keep cycles, joins and broken
// references as explicit named links so an unfinished draft is navigable.
const StoryGraph=(()=>{
  'use strict';
  const S=typeof module!=='undefined' && module.exports ? require('./model.js') : Story;
  const fork=n=>['choice','branch','await'].includes(n.op);
  const label=(n,i)=>{
    if(n.op==='choice')return (n.options[i].text||'未命名选项')+(n.frames&&n.default===i+1?' · 默认':'');
    if(n.op==='await')return i?'超时':'收到信号';
    if(n.op==='branch')return i?'否则':'条件成立';
    return '继续';
  };
  function layout(h,full=false){
    const nodes=new Map(h.nodes.map(n=>[n.id,n])),incoming=new Map();
    for(const n of nodes.values())for(const k of S.targets(n))
      incoming.set(k,(incoming.get(k)||0)+1);
    const groups=[],owner=new Map();
    const join=(n,k)=>!full && !fork(n) && nodes.has(k) && !fork(nodes.get(k))
      && k!==h.start && incoming.get(k)===1;
    const joined=new Set();
    for(const n of nodes.values())for(const k of S.targets(n))if(join(n,k))joined.add(k);
    // Start at chain heads even if the list was reordered. The second pass
    // also gives disconnected, pure cycles a selectable card.
    function chain(first){
      if(owner.has(first.id))return;
      const g={id:first.id,items:[],links:[],from:[],rank:0};
      groups.push(g);
      let n=first;
      while(n&&!owner.has(n.id)){
        g.items.push(n);owner.set(n.id,g);
        const [k]=S.targets(n);
        if(!join(n,k))break;
        n=nodes.get(k);
      }
    }
    for(const n of nodes.values())if(!joined.has(n.id))chain(n);
    for(const n of nodes.values())chain(n);
    for(const g of groups){
      const n=g.items.at(-1);
      S.targets(n).forEach((key,i)=>{
        const to=owner.get(key);
        const link={source:g,to,key,text:label(n,i),timeout:n.op==='await'&&i===1};
        g.links.push(link);if(to)to.from.push(link);
      });
    }
    const ordered=[],visiting=new Set(),done=new Set();
    function visit(g){
      if(!g||done.has(g))return;
      visiting.add(g);
      for(const e of g.links){
        if(visiting.has(e.to))e.back=true;
        else visit(e.to);
      }
      visiting.delete(g);done.add(g);ordered.push(g);
    }
    visit(owner.get(h.start));
    for(const g of groups){g.disconnected=!done.has(g)}
    for(const g of groups)visit(g);
    for(const g of ordered.reverse())for(const e of g.links)if(e.to&&!e.back)
      e.to.rank=Math.max(e.to.rank,g.rank+1);
    const rows=[];
    for(const g of groups)(rows[g.rank]??=[]).push(g);
    return {groups,rows,owner};
  }
  function open(h,here,issues,edit){
    const $=s=>document.getElementById(s);
    const dlg=$('atlas'),jump=$('mapJump'),pane=$('mapPane'),field=$('mapField'),detail=$('mapDetail');
    const index=new Map(h.nodes.map((n,i)=>[n.id,String(i+1).padStart(2,'0')]));
    const title=n=>n.op==='branch'?n.var+' = '+n.value+' ?':n.op==='await'?'等待 '+n.signal:String(S.short(n)||'未填写');
    const timings=n=>n.frames?' · '+Number(n.frames*(h.frameMs||32)/1000).toFixed(1)+' 秒':'';
    const name=n=>n.who&&h.cast[n.who]?h.cast[n.who].name:S.kinds[n.op];
    function child(p,t,c,txt){
      const e=document.createElement(t);e.className=c;
      if(txt!==undefined)e.textContent=txt;
      p.appendChild(e);return e;
    }
    const spot=index.has(here)?here:h.nodes[0].id;
    let plan,key=spot;
    jump.replaceChildren();
    for(const n of h.nodes)jump.add(new Option(index.get(n.id)+'  '+name(n)+'  ·  '+title(n),n.id));
    function details(g){
      detail.replaceChildren();
      const head=child(detail,'div','spread');
      child(head,'h2','','本段节点');
      child(head,'small','',g.items.length+' 个');
      child(detail,'p','dim','点选下方条目，直接回到剧本编辑。');
      for(const n of g.items){
        const entry=child(detail,'button','mapPick'+(key===n.id?' active':''));
        child(entry,'small','',index.get(n.id)+'　'+name(n)+timings(n));
        child(entry,'b','',title(n));
        child(entry,'span','mono',n.id+(n.voice?'　♫':'')+(n.camera?'　◉ '+n.camera.waypoint:''));
        entry.onclick=()=>{dlg.close();edit(n.id)};
        for(const problem of issues.filter(p=>p.tab==='nodes'&&p.id===n.id))
          child(detail,'p','mapProblem',problem.message);
      }
      function linkList(text,entries,forward){
        if(!entries.length)return;
        child(detail,'h3','',text);
        for(const e of entries){
          const n=forward?e.to?.items[0]:e.source.items.at(-1);
          const b=child(detail,'button','mapWay');
          b.disabled=!n;
          child(b,'strong','',e.text+(e.back?' · 循环':''));
          child(b,'span','',n?index.get(n.id)+'　'+title(n):'未找到 '+(e.key||'目标'));
          if(n)b.onclick=()=>locate(n.id,true);
        }
      }
      linkList('通往',g.links,true);
      linkList('来自',g.from,false);
      detail.scrollTop=0;
      detail.querySelector('.mapPick.active')?.scrollIntoView({block:'nearest'});
    }
    function locate(k,scroll=false){
      const chosen=plan.owner.get(k);if(!chosen)return;
      key=k;jump.value=key;
      for(const g of plan.groups){
        g.card.setAttribute('aria-pressed',String(g===chosen));
        for(const link of g.links)if(link.path)link.path.classList.toggle('near',g===chosen||link.to===chosen);
      }
      details(chosen);
      if(scroll)pane.scrollTo({left:chosen.x+115-pane.clientWidth/2,top:chosen.y+43-pane.clientHeight/2});
    }
    function chart(){
      plan=layout(h,$('mapFull').checked); field.replaceChildren();
      const width=232,height=92,dx=274,dy=145;
      const W=Math.max(pane.clientWidth,Math.max(...plan.rows.map(r=>r.length))*dx+114);
      const H=plan.rows.length*dy+12;
      field.style.width=W+'px';field.style.height=H+'px';
      const ns='http://www.w3.org/2000/svg';
      const svg=document.createElementNS(ns,'svg');
      svg.setAttribute('width',W);svg.setAttribute('height',H);svg.setAttribute('aria-hidden','true');
      field.appendChild(svg);
      for(const row of plan.rows)row.forEach((g,i)=>{
        const n=g.items[0],last=g.items.at(-1);
        g.x=Math.floor((W-(row.length-1)*dx-width)/2)+i*dx;
        g.y=g.rank*dy+25;
        const card=g.card=child(field,'button','mapNode '+n.op+(g.disconnected?' missing':''));
        const problem=issues.some(p=>p.tab==='nodes'&&g.items.some(o=>o.id===p.id));
        Object.assign(card.style,{top:g.y+'px',left:g.x+'px',height:height+'px',width:width+'px'});
        card.dataset.node=n.id;
        const bar=child(card,'div','spread');
        child(bar,'b','',index.get(n.id)+'　'+(n.id===h.start?'起点':name(n)));
        child(bar,'small','',problem?'需检查':g.items.length>1?g.items.length+' 个节点':S.kinds[n.op]+timings(n));
        const highlight=g.items.find(item=>item.op==='card'&&item.id!==h.start)||
             g.items.find(item=>item.op==='line'&&n.op!=='card')||n;
        child(card,'span','mapExcerpt',title(highlight));
        const note=fork(last)?g.links.map(l=>l.text).join('  /  '):g.items.length>1?
          g.items.map(x=>S.kinds[x.op]).join(' · '):n.id;
        child(card,'small','mapPath',note);
        card.title=title(highlight)+'\n'+note;
        card.onclick=()=>locate(n.id);
        card.ondblclick=()=>{dlg.close();edit(n.id)};
      });
      let sidetrack=0;
      for(const g of plan.groups)g.links.forEach((e,i)=>{
        if(!e.to)return;
        const a=g.x+width/2+(i-(g.links.length-1)/2)*62,b=g.y+height;
        const c=e.to.x+width/2+(e.to.from.indexOf(e)-(e.to.from.length-1)/2)*Math.min(36,180/e.to.from.length);
        const d=e.to.y, lane=e.back||e.to.rank!==g.rank+1;
        const route=lane?(++sidetrack%6)*6+16:0;
        const rail=e.to.x>=(W-width)/2?W-route:route;
        const path=e.path=document.createElementNS(ns,'path');
        path.classList.toggle('detour',e.back||e.timeout);
        path.setAttribute('d',(lane?
          'M'+a+' '+b+' V'+(b+14)+' H'+rail+' V'+(d-17)+' H'+c+' V'+(d-3):
          'M'+a+' '+b+' C'+a+' '+(b+30)+' '+c+' '+(d-31)+' '+c+' '+(d-3))+
          ' m-4 -5 l4 5 4 -5');
        svg.appendChild(path);
        if(g.links.length>1||e.back){
          const tag=child(field,'button','mapEdge'+(e.timeout||e.back?' detour':''),e.back?'↶ '+e.text:e.text);
          tag.title=e.text+' → '+e.key;
          const x=lane?Math.max(65,Math.min(W-65,(rail+a)/2)):a*.38+c*.62;
          const split=g.links.some(l=>l!==e && l.to===e.to);
          Object.assign(tag.style,{left:(split&&!lane?a+(i-(g.links.length-1)/2)*53:x)+'px',top:(b+(lane?14:27))+'px'});
          tag.onclick=()=>locate(e.key,true);
        }
      });
      locate(key,true);
    }
    jump.onchange=()=>locate(jump.value,true);
    $('mapStart').disabled=!index.has(h.start);
    $('mapStart').onclick=()=>locate(h.start,true);
    $('mapHere').onclick=()=>locate(spot,true);
    $('mapClose').onclick=()=>dlg.close();
    $('mapFull').onchange=chart;
    let drag;
    pane.onpointerdown=e=>{
      if(e.button!==0||e.target.closest('button')||e.pointerType!=='mouse')return;
      drag={x:e.clientX+pane.scrollLeft,y:e.clientY+pane.scrollTop};
      pane.setPointerCapture(e.pointerId);pane.classList.add('drag');
    };
    pane.onpointermove=e=>{if(drag)pane.scrollTo(drag.x-e.clientX,drag.y-e.clientY)};
    pane.onlostpointercapture=()=>{drag=null;pane.classList.remove('drag')};
    dlg.showModal();chart();
    const observer=new ResizeObserver(()=>{if(dlg.open)chart()});
    observer.observe(pane);
    dlg.onclose=()=>{observer.disconnect();field.replaceChildren();detail.replaceChildren()};
  }
  return {layout,open};
})();
if(typeof module!=='undefined'&&module.exports)module.exports=StoryGraph;
