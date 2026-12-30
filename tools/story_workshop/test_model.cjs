// node --test tools/story_workshop/test_model.cjs
const {test}=require('node:test');
const assert=require('node:assert/strict');
const path=require('node:path');
const fs=require('node:fs');
const s=require('./model.js');
const home=process.env.OREO_STORY_EXAMPLE || path.join(__dirname,'../../examples/gameplay/Storywatch');
function fresh(){
  return s.structure(Object.fromEntries(Object.entries(s.paths).map(([k,file])=>
    [k,JSON.parse(fs.readFileSync(path.join(home,file),'utf8'))])));
}
test('the shipped episode resolves the complete story graph and all referenced media',()=>{
  const p=fresh();
  assert.deepEqual(s.lint(p,new Set(fs.readdirSync(home))),[]);
  assert.equal(p.radio.hud.nodes.filter(n=>n.voice).length,16);
  assert.equal(p.radio.hud.nodes.filter(n=>n.op==='choice').length,2);
});
test('rename retargets decisions, incoming edges, entry and timeout',()=>{
  const p=fresh(),h=p.radio.hud;
  const first=h.start;
  s.rename(p,first,'begin');
  assert.equal(h.start,'begin');
  s.rename(p,'lost','notReceived');
  s.rename(p,'rescue','recover');
  assert(h.nodes.some(n=>n.timeout==='notReceived'));
  assert(h.nodes.find(n=>n.id==='spare').options.some(o=>o.to==='recover'));
  assert(s.lint(p).some(e=>e.warn&&e.message.includes('lost')));
  p.flow.plugin='other.plugin';
  assert.deepEqual(s.lint(p),[]);
  assert.throws(()=>s.rename(p,'spare','recover'));
});
test('insert and delete retarget just the affected connections',()=>{
  const p=fresh(), copy=s.clone(p);
  const n=s.insert(p,0,'line');
  assert.equal(p.radio.hud.nodes[0].next,n.id);
  s.remove(p,n.id,n.next);
  assert.deepEqual(p,copy);
});
test('zero duration loops, disconnected nodes and invalid choice defaults',()=>{
  const p=fresh(),nodes=p.radio.hud.nodes;
  nodes.find(n=>n.id==='light').next='light';
  nodes.find(n=>n.id==='spare').default=5;
  assert(s.lint(p).some(e=>e.id==='light'&&!e.warn));
  assert(s.lint(p).some(e=>e.id==='spare'&&!e.warn));
  assert(s.lint(p).some(e=>e.id==='lightLine'&&e.warn));
});
test('missing voices and bad references are diagnosed before IO',()=>{
  const p=fresh(),n=p.radio.hud.nodes.find(n=>n.id==='contact');
  n.voice='../fail.wav';
  assert(s.lint(p).some(e=>e.id==='contact'&&!e.warn));
  for(const name of ['','..','D:/secret.wav','night\\line.wav','..test.wav','/voice.wav','voice.mp3','foo:bar.wav'])
    assert(!s.voice(name));
  const p2=fresh();p2.radio.hud.nodes[1].id=p2.radio.hud.nodes[0].id;
  assert.throws(()=>s.structure(p2));
});
test('the 512-node limit and timing are enforced separately',()=>{
  const p=fresh(), h=p.radio.hud;
  const current=h.nodes.find(n=>n.id==='contact');
  const issues=s.lint(p,null,{points:{1:[1,2]},durations:{[current.voice]:30}});
  assert(issues.some(x=>x.id==='contact'&&x.warn));
  assert(issues.some(x=>x.id==='contact'&&!x.warn));
  while(h.nodes.length<512)s.insert(p,0,'line');
  assert.deepEqual(s.lint(p),[]);
  assert.throws(()=>s.insert(p,0,'line'));
});
test('objective events require a declared target and bounded integer value',()=>{
  const p=fresh();const q=s.insert(p,1,'cue');
  q.name='objective';q.data={id:'bad',op:'set',value:0.3};
  assert.equal(s.lint(p).filter(x=>x.id===q.id&&!x.warn).length,2);
  q.data={id:'convoy',op:'set',value:2};
  assert.deepEqual(s.lint(p),[]);
});

const graph=require('./graph.js');
test('compact cards preserve all choices, joins, external timeouts and the default path',()=>{
  const h=fresh().radio.hud;
  const {groups,owner}=graph.layout(h);
  assert(groups.length<h.nodes.length);
  assert.equal(owner.size,h.nodes.length);
  assert.equal(owner.get('polar'),owner.get('contact'));
  assert.notEqual(owner.get('light'),owner.get('dark'));
  assert.equal(owner.get('open').from.length,2);
  assert.equal(owner.get('spare').links[1].text,'加固北门 · 默认');
  assert.equal(owner.get('listen').links[1].to,owner.get('lost'));
  assert.equal(owner.get('return').links[1].timeout,true);
  for(const g of groups)for(const e of g.links)assert(g.rank<e.to.rank);
  assert.equal(graph.layout(h,true).groups.length,h.nodes.length);
});
test('an unfinished graph stays navigable with joins, cycles and missing targets',()=>{
  const nodes=[
    {id:'go',op:'choice',options:[{to:'loop',text:'回头'},{to:'none',text:'缺失'}]},
    {id:'loop',op:'line',next:'go'},
    {id:'island',op:'pause',next:'island'},
  ];
  for(const full of [false,true]){
    const {owner}=graph.layout({nodes,start:'go'},full);
    assert.equal(owner.get('go').links[1].to,undefined);
    assert(owner.get('loop').links[0].back);
    assert(owner.get('island').disconnected);
    assert(owner.get('island').links[0].back);
  }
});
test('similarly named objectives in another project have no station dependencies',()=>{
  const p=fresh();
  // This case models a project without the optional battlefield module.
  delete p.tactics;
  p.goals.hud.goals.pop();
  assert(s.lint(p).some(e=>e.warn&&e.message.includes('snow')));
  p.flow.plugin='sample.base';
  assert.deepEqual(s.lint(p),[]);
});
test('a tracked objective supports waypoint zero and missing map points are diagnosed',()=>{
  const p=fresh(),g=p.goals.hud.goals[0];
  const metadata={points:Object.fromEntries(Array.from({length:44},(_,i)=>[i,[i%8,Math.floor(i/8)]]))};
  g.waypoint=0;assert.deepEqual(s.lint(p,null,metadata),[]);
  g.waypoint=144;
  assert(s.lint(p,null,metadata).some(e=>e.id===g.id&&e.tab==='goals'&&!e.warn));
  delete g.waypoint;
  assert(s.lint(p,null,metadata).some(e=>e.id===g.id&&e.message.includes('标记')));
  delete g.marker;
  assert.deepEqual(s.lint(p,null,metadata),[]);
});
test('bubbles accept live actors and fixed points, with strict timing and references',()=>{
  const ok=fresh();
  const h=ok.radio.hud;
  assert.equal(h.nodes.find(n=>n.id==='route').bubble,'gate');
  assert.equal(h.bubbles.find(b=>b.id==='scarf').subject,3);
  assert.equal(h.bubbles.find(b=>b.id==='knock').waypoint,5);
  for(const bad of [{subject:0},{waypoint:0},{frames:0},{frames:5401},{text:' '},{text:'一'.repeat(49)},
                    {speaker:'x\t'},{speaker:'人'.repeat(11)},{color:'#abc'},{lift:181},{id:h.bubbles[1].id}]){
    const p=fresh();Object.assign(p.radio.hud.bubbles[0],bad);
    assert(s.lint(p).some(e=>e.tab==='bubbles'&&!e.warn),JSON.stringify(bad));
  }
  const pause=h.nodes.find(n=>n.op==='cue');
  assert.equal(h.nodes.find(n=>n.id==='reinforce').bubble,'reserve');
  pause.bubble='dispatch';
  assert.deepEqual(s.lint(ok),[]);
  const first=h.nodes.find(n=>n.op==='line'&&n.shot?.mode==='movie');
  first.bubble='gate';
  assert(s.lint(ok).some(e=>e.id===first.id&&e.message.includes('过场')));
  delete first.bubble;
  h.bubbles=h.bubbles.filter(b=>b.id!=='gate');
  assert(s.lint(ok).some(e=>e.id==='route'&&e.message.includes('气泡')));
  h.bubbles=[null];
  assert.throws(()=>s.structure(ok));
});
test('marker labels reserve space for counters and enum controls validate',()=>{
  const p=fresh(),g=p.goals.hud.goals.find(g=>g.id==='convoy');
  assert.equal(g.marker.icon,'escort');
  for(const icon of Object.keys(s.markerIcons)){
    g.marker={icon,text:'接应',edge:false,lift:180,progress:true};
    assert.deepEqual(s.lint(p),[]);
  }
  for(const marker of [{icon:'target'},{lift:-1},{text:'123456',progress:true},{text:'\t'},{edge:1},{color:'red'}]){
    g.marker=marker;
    assert(s.lint(p).some(e=>e.tab==='goals'&&e.id==='convoy'&&!e.warn),JSON.stringify(marker));
  }
  g.marker=[];assert.throws(()=>s.structure(p));
});
test('projects authored before battlefield callouts need no migration',()=>{
  const p=fresh(),h=p.radio.hud;
  delete p.tactics;
  delete h.bubbles;
  for(const n of h.nodes)delete n.bubble;
  for(const d of p.goals.hud.goals)delete d.marker;
  assert.deepEqual(s.lint(s.structure(p)),[]);
});
test('director tracks accept the shipped cuts, live fallback and presets',()=>{
  const p=fresh(), shots=p.radio.hud.nodes.filter(n=>n.shot);
  assert.equal(shots.length,7);
  assert.equal(shots.filter(n=>n.shot.mode==='movie').length,4);
  assert.equal(shots[1].shot.camera[0].subject,1);
  const end=shots[3].shot.camera.at(-1);
  assert.equal(end.waypoint,4);
  assert.equal(end.playerZoom,true);
  assert.deepEqual(s.shotIssues(shots[4],p.radio.hud.skies),[]);
  assert.equal(shots.at(-1).shot.mode,'radio');
});
test('weather keys and presets use the same ranges as scene playback',()=>{
  const n={op:'line',frames:180,shot:{mode:'radio',weather:[
    {at:0,sky:'front',rain:200,temperature:-60},
    {at:90,snow:200,temperature:60,wind:-180,speed:300},
  ]}};
  const skies={front:{fog:100,sand:100,storm:100}};
  assert.deepEqual(s.shotIssues(n,skies),[]);
  for(const [key,value] of Object.entries({rain:201,temperature:-61,fog:101,sand:-1,storm:101,snow:0.5})){
    const invalid=s.clone(n);
    invalid.shot.weather[1][key]=value;
    assert.ok(s.shotIssues(invalid,skies).length,key);
  }
  assert.ok(s.shotIssues(n,{front:{storm:101}}).length);
});
test('bad track data cannot silently reach an export',()=>{
  const n=fresh().radio.hud.nodes[0];
  for (const shot of [
    {camera:[{at:7,waypoint:0}]},{camera:[{at:0,waypoint:4,subject:5}]},
    {camera:[{at:0,waypoint:2},{at:0,waypoint:2}]},
    {weather:[{at:0},{at:127}]},{weather:[{at:0,ambient:-1}]},
    {weather:[{at:0,args:{pulse:155}}]}, {weather:[{at:0,sky:'off'}]},
    {mode:'radio'}, {mode:'guide'}, {filter:'../scene.wgsl'},
    {frames:0}, {frames:5401}, {mode:'weird'}, {weather:new Array(65).fill({at:0})},
  ])assert.ok(s.shotIssues({...n,shot:{...n.shot,...shot}}).length,JSON.stringify(shot));
  assert.ok(s.shotIssues(n,{}, {0:[1,1]}).some(x=>x.includes('路径点')));
});
test('retiming dense bursts never collapses consecutive keys',()=>{
  const shot=fresh().radio.hud.nodes[0].shot;
  const copy=s.clone(shot);
  assert.equal(s.retimeShot(shot,3),false);assert.deepEqual(shot,copy);
  assert.equal(s.retimeShot(shot,24),true);
  for(const track of [shot.camera,shot.weather]){
    assert.equal(track[0].at,0);assert.equal(track.at(-1).at,24);
    for(let i=1;i<track.length;i++)assert.ok(track[i].at>track[i-1].at);
  }
});

test('stage records do not alias, and every actor, route and rule stays local',()=>{
  const p=fresh(),d=s.tactics;
  p.flow.plugin='my.campaign';
  const initial=s.clone(p);
  d.cloneStage(p,'station','west');
  const b=d.bank(p,'west');
  assert.equal(d.sheets(p)[1].entry,'polar');
  d.rename(p,'marks','north','slope','west');
  assert(b.events.some(x=>x.zone==='slope'));
  d.rename(p,'cast','second','west2','west');
  assert(b.tracks[1].actors.includes('west2'));
  assert(b.events.some(x=>x.actor==='west2'));
  d.rename(p,'tracks','escort','newEscort','west');
  assert(b.events.some(x=>x.track==='newEscort'));
  b.marks[0].points[0]=4;
  assert.deepEqual(d.bank(p,'station'),d.bank(initial,'station'));
  assert.deepEqual(s.lint(p),[]);
  d.removeStage(p,'west');assert.deepEqual(p,initial);
});
test('entries, event pages and cross-plugin referrers track rewiring',()=>{
  const p=fresh(),d=s.tactics,ev=d.bank(p,'station').events;
  ev.push({id:'incoming',on:'page',key:'polar',say:'east'});
  s.rename(p,'polar','opening');
  assert.equal(d.sheets(p)[0].entry,'opening');
  assert.equal(ev.at(-1).key,'opening');
  assert.equal(d.references(p,'bubbles','east').length,2);
  assert(d.references(p,'goals','snow').length>=3);
  s.remove(p,'opening','contact');
  assert.equal(ev.at(-1).key,'contact');
  assert.equal(d.sheets(p)[0].entry,'contact');
  assert(!s.lint(p).some(x=>!x.warn));
});
test('map shape, real point, selector, formation, guard, trigger and speech validation',()=>{
  for(const edit of [
    b=>b.marks[0].radius=25,b=>b.marks[1].points=[1,1],b=>b.marks[1].points=[0],
    b=>b.marks[1].points=Array.from({length:17},(_,i)=>i),b=>b.marks[1].color='#GGGGGG',
    b=>b.marks[4].goal='missing',b=>b.marks[3].initial=true,b=>b.marks[1].triggerOnly=true,
    b=>b.cast[2].ordinal=2,b=>b.cast[2].type='../evil',b=>b.tracks[0].actors=['second','second'],
    b=>b.tracks[0].steps.length=0,b=>b.tracks[0].steps[0].form='line',b=>b.tracks[0].steps[0].spacing=0,
    b=>b.tracks[0].steps[0].timeout=18001,b=>b.tracks[0].steps[0].retry=-1,b=>b.tracks[1].steps=[{op:'attack',target:'lead'}],
    b=>b.tracks[2].steps=[{op:'wait',frames:0}],b=>b.tracks[2].steps=[{op:'turn',dir:256}],
    b=>b.events[0].key='gone',b=>b.events[1].zone='return',b=>b.events[1].priority=11,b=>b.events[3].ttl=0,
    b=>b.events[3].times=0,b=>b.events[3].delay=-1,b=>b.events[3].cooldown=-1,b=>b.events[8].say='disappeared',
    b=>b.events[9].mark='intake',b=>b.events[9].show='true',b=>b.events[6].percent=100,
    b=>b.events[7].range=49,b=>b.events[7].speaker='unknown',b=>b.events[7].say='blackout',
    b=>b.events[10].goal='doctor',b=>b.events[12].track='bad',
  ]){
    const p=fresh();edit(s.tactics.bank(p,'station'));
    assert(s.lint(p).some(x=>x.tab==='tactics'&&!x.warn),String(edit));
  }
  const p=fresh();
  const points=Object.fromEntries(Array.from({length:44},(_,i)=>[i,[i%8,i]]));
  points[42]=[90,91];points[43]=[42,92];delete points[22];
  const problems=s.lint(p,null,{maps:{'project/polar.map':points}});
  assert(problems.some(m=>m.id==='intake'&&m.message.includes('48')));
  assert(problems.some(m=>m.id==='inbound'&&m.message.includes('22')));
});
test('chapter sequencing follows earlier requirements without mutating on a rejected edit',()=>{
  const p=fresh(),d=s.tactics;
  assert.throws(()=>d.cloneStage(p,'station','Bad/id'));
  assert.throws(()=>d.cloneStage(p,'station','station'));
  assert.throws(()=>d.removeStage(p,'station'));
  d.cloneStage(p,'station','south');
  d.cloneStage(p,'south','final');
  const a=p.flow.stages;
  assert.deepEqual(d.dependencies(p,a[2]),['south']);
  a[1].requires=[];a[2].requires=['station','south'];
  assert.deepEqual(s.lint(p),[]);
  assert.throws(()=>d.removeStage(p,'south'));
  a[1].requires=['final'];
  assert(s.lint(p).some(x=>x.kind==='chapter'&&!x.warn));
  a[1].requires=['station','station'];
  assert(s.lint(p).some(x=>x.kind==='chapter'&&!x.warn));
  delete a[1].requires;
  d.sheets(p)[2].entry='ghostOpening';
  assert(s.lint(p).some(x=>x.stage==='final'&&!x.warn));
  p.tactics.hud.sheets[0].marks.push({id:'dup',kind:'box'});
  assert.throws(()=>s.structure(p));
});
test('sparse 128-stage campaign, hard cap and per-stage map resolution',()=>{
  const p=fresh(),d=s.tactics;
  p.flow.plugin='my.campaign';
  const a=p.flow.stages;
  for(let i=1;i<128;i++){
    const id='s'+i;
    a.push({id,title:id,map:'project/north.map',objective:'行军'});
    d.addStage(p,id);
    d.sheets(p)[i].entry=p.radio.hud.nodes.find(n=>n.op==='end').id;
    d.bank(p,id).marks.push({id:'camp',kind:'circle',points:[210],color:'#008888',radius:3,initial:true});
  }
  assert.equal(d.sheets(p).length,128);
  assert.throws(()=>d.cloneStage(p,'station','overflow'));
  const origin=Object.fromEntries(Array.from({length:44},(_,i)=>[i,[i+20,40]]));
  const problems=points=>s.lint(p,null,{maps:{'project/polar.map':origin,'project/north.map':points}}).filter(x=>!x.warn);
  assert.deepEqual(problems({210:[1,1]}),[]);
  assert.equal(problems({209:[1,1]}).length,127);
});
test('shared scenes and speaker positions are validated on the maps using them',()=>{
  const p=fresh(),d=s.tactics,h=p.radio.hud;
  d.cloneStage(p,'station','west');
  p.flow.stages[1].map='project/west.map';
  const base=Object.fromEntries(Array.from({length:44},(_,i)=>[i,[i+20,40]]));
  const meta={maps:{'project/polar.map':base,'project/west.map':{...base,71:[3,7]}}};
  const card=s.clone(h.nodes[0]);
  card.id='newTitle';
  card.shot.camera[0].waypoint=71;
  h.nodes.push(card);
  d.sheets(p)[1].entry=card.id;
  h.bubbles.push({id:'hill',waypoint:71,text:'山口到了。'});
  d.bank(p,'west').events.push({id:'pass',on:'start',say:'hill'});
  const errors=()=>s.lint(p,null,meta).filter(x=>!x.warn);
  assert.deepEqual(errors(),[]);
  assert.deepEqual(Array.from(s.stageUsers(p).nodes.get(card.id),x=>x.id),['west']);
  d.sheets(p)[0].entry=card.id;
  d.bank(p,'station').events.push({id:'pass',on:'start',say:'hill'});
  assert(errors().some(x=>x.id===card.id&&x.message.includes('station')));
  assert(errors().some(x=>x.id==='hill'&&x.message.includes('station')));
});
test('chapter clones retain bindings referenced by the active mission script',()=>{
  const p=fresh(),d=s.tactics;
  d.cloneStage(p,'station','east');
  const b=d.bank(p,'east');
  assert.throws(()=>d.rename(p,'cast','second','wrong','east'));
  delete b.cast.find(a=>a.id==='lead').type;
  b.tracks=b.tracks.filter(v=>v.id!=='march');
  p.tactics.act_east.tracks=b.tracks;
  const errors=s.lint(p).filter(x=>x.stage==='east'&&!x.warn);
  assert(errors.some(x=>x.id==='lead'));
  assert(errors.some(x=>x.message.includes('march')));
});
test('source JSON is compacted only when required, measured in UTF-8 and re-readable',()=>{
  const p=fresh(),d=s.tactics;
  assert.equal(d.documentJSON(p.radio),JSON.stringify(p.radio,null,2)+'\n');
  const rows=Array.from({length:8000},(_,i)=>({i,tag:'冰'}));
  assert.ok(Buffer.byteLength(JSON.stringify(rows,null,2))>d.fileLimit);
  assert.ok(d.bytes(rows)<d.fileLimit);
  assert.equal(d.bytes(rows),Buffer.byteLength(d.documentJSON(rows)));
  assert.deepEqual(JSON.parse(d.documentJSON(rows)),rows);
  p.radio.hud.notes='冰'.repeat(90000);
  assert(s.lint(p).some(x=>!x.warn&&x.message.includes('256 KiB')));
});
test('integer formation destinations mirror issued orders before pathfinding',()=>{
  const d=s.tactics.formation;
  const v=form=>d([74,80],{op:'move',form},3);
  assert.deepEqual(v('diagonal'),[[73,79],[74,80],[75,81]]);
  assert.deepEqual(v('rank'),[[74,80],[74,81],[74,82]]);
  assert.deepEqual(v('wedge'),[[74,80],[75,79],[75,81]]);
  assert.deepEqual(d([92,80],{op:'retreat',form:'column',spacing:2},3),[[92,80],[94,80],[96,80]]);
  assert.deepEqual(d([96,72],{op:'wait'},2),[]);
});
test('branch previews keep source locks, joins, free starts and malformed edits distinct',()=>{
  const p=fresh(),d=s.tactics;
  d.cloneStage(p,'station','west');
  d.cloneStage(p,'station','east');
  d.cloneStage(p,'east','relay');
  const a=p.flow.stages;
  assert.deepEqual(a[2].requires,['station']);
  a[3].requires=['west','east'];
  const before=JSON.stringify(p);
  const g=d.chapterGraph(p);
  assert.equal(g.depth,3);assert.equal(g.width,2);
  assert.deepEqual(g.nodes.map(n=>[n.level,n.column]),[[0,0],[1,-.5],[1,.5],[2,0]]);
  assert.deepEqual(g.edges.map(e=>[e.from.index,e.to.index]),[[0,1],[0,2],[1,3],[2,3]]);
  assert.equal(JSON.stringify(p),before);
  a[2].requires=[];
  assert.equal(d.chapterGraph(p).nodes[2].level,0);
  a[2].requires=['east','relay','missing'];
  const invalid=d.chapterGraph(p);
  assert.equal(invalid.nodes[2].invalid,true);
  assert.equal(invalid.edges.length,3);
  assert.ok(s.lint(p).some(m=>m.kind==='chapter'&&!m.warn));
});

test('script chapters use their own actor table and include Lua dialogue entries in previews',()=>{
  const p=fresh(),d=s.tactics;
  assert.equal(d.required(p,'station','cast','second'),true);
  assert.equal(d.required(p,'station','cast','second',true),false);
  d.rename(p,'cast','second','wing','station',true);
  assert(d.lint(p).some(e=>e.message.includes('second')));
  assert(!d.lint(p,{scripted:true}).some(e=>e.message.includes('second')));
  p.radio.hud.nodes.push({op:'end',id:'lua.entry'});
  const lint=entries=>s.lint(p,new Set(fs.readdirSync(home)),{scripted:true,entries});
  assert(lint([]).some(e=>e.warn&&e.id==='lua.entry'));
  assert(!lint(['lua.entry']).some(e=>e.id==='lua.entry'));
});
