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
  p.goals.hud.goals.pop();
  assert(s.lint(p).some(e=>e.warn&&e.message.includes('snow')));
  p.flow.plugin='sample.base';
  assert.deepEqual(s.lint(p),[]);
});
test('a tracked objective supports waypoint zero and missing map points are diagnosed',()=>{
  const p=fresh(),g=p.goals.hud.goals[0];
  const metadata={points:Object.fromEntries(Array.from({length:14},(_,i)=>[i,[7,3]]))};
  g.waypoint=0;assert.deepEqual(s.lint(p,null,metadata),[]);
  g.waypoint=34;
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
