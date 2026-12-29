'use strict';
// A single file per edit. Nothing is applied until source revision and validation both succeed.
const editCampaign=(()=>{
  const dialog=$('rulesDialog'), detail=$('ruleDetail');
  const sectionName={level:'关卡',variable:'变量',ending:'结局',cast:'角色库',plan:'测试方案'};
  const filename={level:'flow.json',variable:'flow.json',ending:'flow.json',cast:'Library/characters.json',plan:'QA.json'};
  const own=(o,k)=>Object.prototype.hasOwnProperty.call(o,k);
  let doc=null,source=null,initial='',section='',key='',pending=false;
  const story=()=>doc.story||{};
  const variables=()=>story().variables||{};
  const endings=()=>story().endings||[];
  const vals=()=>Object.entries(variables());
  const focusType=k=>sectionName[k]||k;
  const isFlag=v=>typeof v.default==='boolean';
  const named=(t,c='hint')=>node('p',c,t);
  const heading=t=>node('h3','',t);
  const row=(...items)=>{const r=node('div','ruleGrid');r.append(...items);return r;};
  const actions=(...items)=>{const r=node('div','ruleActions');r.append(...items);return r;};
  function status(text='',bad=false){
    $('ruleStatus').className=bad?'error':'hint';
    label('ruleStatus',text);
  }
  function change(){
    dialog.dataset.changed=JSON.stringify(doc)!==initial?'1':'0';
    status(dialog.dataset.changed==='1'?'更改尚未写入工程。保存前会检查并备份原文件。':'');
  }
  function bind(name,field){
    const wrap=node('label','ruleField');
    field.setAttribute('aria-label',name);
    wrap.append(node('span','',name),field);
    return wrap;
  }
  function field(name,object,prop,options={}){
    const input=node(options.multiline?'textarea':'input');
    if(options.multiline)input.rows=3;
    const number=options.min!==undefined;
    if(number){
      input.type='number';input.min=options.min;input.max=options.max;input.step=1;
    }else if(options.color)input.type='color';
    else input.maxLength=options.maxLength||64;
    input.value=object[prop]??options.fallback??'';
    input.required=!!options.required;
    input.placeholder=options.placeholder||'';
    input.oninput=()=>{
      if(!input.value&&!options.required)delete object[prop];
      else object[prop]=number?input.valueAsNumber:input.value;
      change();
      if(options.list)drawList();
    };
    return bind(name,input);
  }
  function select(name,options,value,fn){
    const sel=node('select');
    setOptions(sel,options,String(value));
    sel.onchange=()=>{fn(sel.value);change();};
    return bind(name,sel);
  }
  function toggle(name,object,prop,fallback=false){
    const wrap=node('label','ruleCheck'),input=node('input');
    input.type='checkbox';input.checked=object[prop]??fallback;
    input.onchange=()=>{object[prop]=input.checked;change();};
    wrap.append(input,node('span','',name));
    return wrap;
  }
  function typed(name,object,prop,spec){
    if(isFlag(spec))return select(name,[['true','是'],['false','否']],object[prop],v=>object[prop]=v==='true');
    return field(name,object,prop,{min:spec.min??-1000000,max:spec.max??1000000,required:true});
  }
  function removeButton(text,fn){
    return button(text,()=>{if(!pending&&confirm('确定'+text+'？点击「检查并保存」后写入磁盘。')){fn();change();draw();}},'light removeRule');
  }
  function contents(){
    if(section==='level')return doc.stages.map(s=>[s.id,s.title]);
    if(section==='ending')return endings().map(s=>[s.id,s.title]);
    if(section==='variable')return vals().map(([k,v])=>[k,v.title]);
    if(section==='cast')return Object.entries(doc).map(([k,v])=>[k,v.name]);
    return [['','通用设置'],...(meta.stages||[])];
  }
  function drawList(){
    const rows=contents(),box=$('ruleItems');
    if(!rows.some(([k])=>k===key))key=rows[0]?.[0]??'';
    box.replaceChildren();
    for(const [i,[k,name]] of rows.entries()){
      const b=button('',()=>{key=k;draw();},'ruleItem'+(key===k?' current':''),k);
      b.append(node('span','ordinal',pad(i+1)),node('span','',name||k));
      box.append(b);
    }
    $('addItem').hidden=!['variable','ending','cast'].includes(section);
    label('ruleIdName','新增'+focusType(section));
    $('ruleId').maxLength=section==='variable'?32:48;
  }
  function ruleConditions(item,isLast=false){
    detail.append(heading(section==='ending'?'命中条件':'解锁条件'));
    if(isLast){
      detail.append(named('其他结局的条件都不满足时，进入这个结局。最后一个结局不设条件。'));return;
    }
    const list=item.when||[];
    if(list.length)detail.append(named('需要同时满足下列所有条件。'));
    else detail.append(named(section==='ending'?'请至少设置一个条件。':'仅按前置关卡解锁。'));
    for(const [i,test] of list.entries()){
      const spec=variables()[test.key];
      if(!spec){
        detail.append(actions(named('缺少变量 '+test.key,'error'),button('移除',()=>{list.splice(i,1);change();draw();},'light')));
        continue;
      }
      const keys=vals().map(([id,v])=>[id,v.title||id]);
      const ops=[['eq','等于'],['ne','不等于']];
      if(!isFlag(spec))ops.push(['ge','不小于'],['gt','大于'],['le','不大于'],['lt','小于']);
      const group=node('div','ruleCondition');
      group.append(select('变量',keys,test.key,v=>{
        test.key=v;test.value=variables()[v].default;test.op='eq';draw();
      }),select('比较',ops,test.op||'eq',v=>test.op=v),typed('值',test,'value',spec),
      button('移除',()=>{list.splice(i,1);if(!list.length)delete item.when;change();draw();},'light removeRule'));
      detail.append(group);
    }
    const add=button('＋ 添加条件',()=>{
      const [id,v]=vals()[0];
      if(!item.when)item.when=[];
      item.when.push({key:id,op:'eq',value:v.default});change();draw();
    },'light');
    add.disabled=!vals().length||list.length>=64;
    detail.append(actions(add));
    if(!vals().length)detail.append(named('先到「变量」定义一个跨关变量。'));
  }
  function level(){
    const pos=doc.stages.findIndex(s=>s.id===key),s=doc.stages[pos];
    detail.append(row(field('关卡标题',s,'title',{required:true,maxLength:80,list:true}),
      field('所在卷',s,'volume',{maxLength:48,placeholder:'未分卷'})),
      field('行动目标',s,'objective',{maxLength:160,required:true}),
      field('任务简报',s,'briefing',{multiline:true,maxLength:1024}),
      row(field('首通奖励',s,'reward',{min:0,max:1000000,fallback:0}),
        actions(toggle('解锁前隐藏',s,'hidden'),toggle('本路线终章',s,'finale'))));
    if(pos){
      detail.append(heading('前置关卡'));
      const parents=doc.stages.slice(0,pos),prev=parents.at(-1);
      const kind=!own(s,'requires')?'auto':!s.requires.length?'open':'custom';
      detail.append(select('开放方式',[['auto','按顺序 · 通关「'+prev.title+'」'],['open','无需前置关卡'],['custom','以下关卡全部完成']],kind,v=>{
        if(v==='auto')delete s.requires;
        else s.requires=v==='open'?[]:[prev.id];
        draw();
      }));
      if(kind==='custom'){
        const box=node('div','requires');
        for(const part of parents){
          const ctrl=node('input');ctrl.type='checkbox';ctrl.checked=s.requires.includes(part.id);
          ctrl.onchange=()=>{
            s.requires=ctrl.checked?[...s.requires,part.id]:s.requires.filter(id=>id!==part.id);
            change();if(!s.requires.length)draw();
          };
          const wrap=node('label','ruleCheck');wrap.append(ctrl,node('span','',part.title));box.append(wrap);
        }
        detail.append(box);
      }
    }else detail.append(named('首关需要满足初始剧情值，否则无法开局。'));
    ruleConditions(s);
  }
  function references(id){
    return [...doc.stages,...endings()].filter(s=>s.when?.some(c=>c.key===id)).map(s=>s.title);
  }
  function variable(){
    const v=variables()[key],refs=references(key);
    const mode=select('变量类型',[['flag','开关'],['int','整数']],isFlag(v)?'flag':'int',type=>{
      if(type==='flag'){v.default=false;delete v.min;delete v.max;}
      else Object.assign(v,{min:0,max:10,default:0});
      draw();
    });
    mode.querySelector('select').disabled=!!refs.length;
    detail.append(row(field('显示名称',v,'title',{required:true,list:true}),mode));
    if(!isFlag(v))detail.append(row(field('下限',v,'min',{min:-1000000,max:1000000,fallback:-1000000}),
      field('上限',v,'max',{min:-1000000,max:1000000,fallback:1000000})));
    detail.append(typed('默认值',v,'default',v),heading('关卡与结局引用'),
      named(refs.length?refs.join('、')+'。解除以上引用后可以修改类型或移除变量。':'未用于解锁或结局。修改前也请核对脚本和测试断言。'));
    const code=node('pre','ruleCode','Campaign.get("'+key+'")\nCampaign.set("'+key+'",'+JSON.stringify(v.default)+')');
    const rm=removeButton('移除变量',()=>delete doc.story.variables[key]);rm.disabled=!!refs.length;
    detail.append(code,actions(rm));
  }
  function ending(){
    const list=endings(),i=list.findIndex(item=>item.id===key),e=list[i],last=i===list.length-1;
    const shift=d=>{[list[i],list[i+d]]=[list[i+d],list[i]];change();draw();};
    const up=button('上移',()=>shift(-1),'light'),down=button('下移',()=>shift(1),'light');
    up.disabled=!i||last;down.disabled=i>=list.length-2;
    const rm=removeButton('移除结局',()=>list.splice(i,1));
    rm.disabled=last&&list.length>1;
    detail.append(field('结局标题',e,'title',{maxLength:80,required:true,list:true}),
      named('从上往下依次判断，满足条件的第一项生效。最后一项用来接收其余情况。'),
      actions(up,down,rm));
    ruleConditions(e,last);
  }

  function person(){
    const c=doc[key];
    const actors=catalog?.stages?.filter(s=>s.roles.includes(key)).map(s=>s.title)||[];
    detail.append(row(field('姓名',c,'name',{required:true,maxLength:6,list:true}),
      field('身份',c,'role',{required:true,maxLength:16})));
    const imageMode=select('头像来源',[['image','PNG 文件'],['portrait','现有头像控件'],['none','仅显示姓名和身份']],
      c.portrait!==undefined?'portrait':c.image!==undefined?'image':'none',v=>{
        delete c.image;delete c.portrait;
        if(v!=='none')c[v]='';
        draw();
      });
    detail.append(row(imageMode,field('发言颜色',c,'color',{color:true,fallback:'#74dac7'})));
    if(c.image!==undefined){
      detail.append(field('图片文件名',c,'image',{required:true,maxLength:48,placeholder:'如　radio-lin.png'}),
        named('将头像放入 Library/Media 或对应关卡的 Media 目录。只填文件名。'));
    }else if(c.portrait!==undefined){
      detail.append(field('头像控件编号',c,'portrait',{required:true,maxLength:48}),
        named('对应 Plugins/Radio/ui.json 中已有的图片控件。'));
    }
    detail.append(field('创作备注',c,'notes',{multiline:true,maxLength:800}),
      heading('使用此编号的关卡'),named(actors.join('、')||'还没有关卡引用该编号。'));
    const rm=removeButton('移除角色',()=>delete doc[key]);
    rm.disabled=!!actors.length;detail.append(actions(rm));
  }
  function plan(){
    if(key){
      const settings=doc.stages?.[key]||{};
      const opt={placeholder:'沿用通用设置'};
      detail.append(heading(chapterName(key)),named('本页只改变测试条件。清空数值后使用通用设置。'),
        row(field('本关帧数上限',settings,'frames',{...opt,min:15,max:18000,fallback:doc.frames??3600}),
          field('点选间隔（帧）',settings,'delay',{...opt,min:2,max:120,fallback:doc.delay??15})),
        row(field('存档帧',settings,'checkpoint',{min:1,max:1200,fallback:10}),
          field('读档后复跑帧数',settings,'repeatFrames',{min:1,max:240,fallback:4})),
        select('对白推进方式',[['inherit','跟随通用设置'],['yes','自动点击下一句'],['no','仅等待和选择']],
          !own(settings,'advance')?'inherit':settings.advance?'yes':'no',v=>{
            if(v==='inherit')delete settings.advance;else settings.advance=v==='yes';
            (doc.stages??={})[key]=settings;
          }));
      detail.oninput=()=>{(doc.stages??={})[key]=settings;change();};
      detail.append(actions(button('恢复通用设置',()=>{if(doc.stages)delete doc.stages[key];change();draw();},'light')));
      return;
    }
    const difficulty=doc.difficulty||((meta.difficulties||[]).some(([k])=>k==='story')?'story':meta.difficulties?.[0]?.[0]);
    const compare=doc.compareSkip??true;
    detail.append(row(select('实测难度',meta.difficulties||[],difficulty,v=>doc.difficulty=v),
      field('场数上限',doc,'maxRuns',{min:1,max:1024,fallback:Math.max(48,3*(meta.stages||[]).length)})),
      row(field('每场帧数上限',doc,'frames',{min:15,max:18000,fallback:3600}),
        field('点选间隔（帧）',doc,'delay',{min:2,max:120,fallback:15})),
      select('正常播放与跳读对照',[['all','每条完整路线'],['true','仅第一条路线'],['false','不做对照']],compare,
        v=>doc.compareSkip=v==='all'?'all':v==='true'),
      actions(toggle('自动点击下一句',doc,'advance',true),toggle('重玩保护',doc,'replay',true),
        toggle('逐关存读档',doc,'checkpoints',true)),heading('指定情境'),
      named('共有 '+(doc.cases||[]).length+' 条指定路线和 '+(doc.incidents||[]).length+' 个阵亡情境。要修改这些步骤，请打开右上角的源文件。'));
    for(const test of doc.cases||[])detail.append(entry(test.title,test.steps.map(s=>chapterName(s.stage)).join(' → ')));
    for(const test of doc.incidents||[])detail.append(entry(chapterName(test.stage)+' · '+test.actor,test.node+' → '+test.expect));
    detail.append(named('这套方案供「全战役测试」使用。达到场数上限后会报告未覆盖的内容。','ruleInfo'));
  }
  function draw(){
    detail.oninput=null;
    drawList();
    detail.replaceChildren();detail.scrollTop=0;
    each('#ruleTypes button',b=>b.classList.toggle('chosen',b.dataset.for===section));
    if(!key&&section!=='plan'){
      detail.append(heading('添加第一个'+focusType(section)),named(section==='ending'?
        '先建立兜底结局。后续结局会插在它之前，再为每项指定条件。':
        '从左下角输入编号。保存后，脚本可用同一编号引用它。'));return;
    }
    if(key)detail.append(node('div','ruleKey',key));
    ({level,variable,ending,cast:person,plan})[section]();
  }
  $('addRule').onclick=()=>{
    const id=$('ruleId').value.trim();
    const str=section==='variable'?/^[A-Za-z][A-Za-z0-9_]{0,31}$/:section==='ending'?/^[a-z][a-z0-9_-]{0,47}$/:/^[a-zA-Z][a-zA-Z0-9_.-]{0,47}$/;
    if(!str.test(id))return status(section==='variable'?'变量编号以英文字母开头，可用英文字母、数字和下划线。':
      section==='ending'?'结局编号以小写字母开头，可用小写字母、数字、短横线和下划线。':'角色编号以英文字母开头，只能使用英文、数字、点号、短横线和下划线。',true);
    if(contents().some(([k])=>k===id))return status('该编号已在使用。',true);
    if(contents().length>={ending:32,variable:64,cast:512}[section])return status('数量已达到上限。',true);
    if(section==='variable'){
      const dict=((doc.story??={}).variables??={});
      dict[id]={title:'新变量',default:false};
    }else if(section==='ending'){
      if(endings().length&&!vals().length)return status('新增条件结局前，请先到「变量」定义判断条件。',true);
      const list=((doc.story??={}).endings??=[]);
      if(!list.length)list.push({id,title:'默认结局'});
      else{
        const [first,v]=vals()[0];
        list.splice(list.length-1,0,{id,title:'新结局',when:[{key:first,value:isFlag(v)?!v.default:v.default}]});
      }
    }else if(section==='cast')doc[id]={name:'新角色',role:'通信员',color:'#74dac7'};
    key=id;$('ruleId').value='';change();draw();
    $('ruleItems').querySelector('.current')?.scrollIntoView({block:'nearest'});
    const first=detail.querySelector('input');if(first){first.focus();first.select();}
  };
  function jump(next){
    section=next;
    key=section==='level'?meta.stage:'';
    $('ruleId').value='';draw();$('ruleItems').querySelector('.current')?.scrollIntoView({block:'nearest'});
  }
  function discard(){
    if(pending)return false;
    if(dialog.dataset.changed==='1'&&!confirm('更改还未写入磁盘。放弃并关闭？'))return false;
    dialog.close();return true;
  }
  $('cancelRules').onclick=discard;
  $('rawRules').onclick=()=>{if(discard())goSource(source.file);};
  dialog.addEventListener('cancel',e=>{e.preventDefault();discard();});
  dialog.addEventListener('keydown',e=>{
    if(e.key==='Enter'&&e.target===$('ruleId')){e.preventDefault();$('addRule').click();}
    if(e.ctrlKey&&e.key.toLowerCase()==='s'){e.preventDefault();$('saveRules').click();}
  });
  $('saveRules').onclick=async()=>{
    if(busy||pending)return;
    if(dialog.dataset.changed!=='1'){dialog.close();return;}
    const bad=detail.querySelector(':invalid');
    if(bad){bad.reportValidity();return;}
    const text=JSON.stringify(doc,null,2)+'\n';
    const project=state.project;
    pending=true;
    $('rulesDialog').querySelector('.rulesBody').inert=true;
    $('saveRules').disabled=true;
    status('检查关卡与引用，核对磁盘版本…');
    const result=await execute('save',{file:source.file,base:source.hash,text,structured:true},'核对工程');
    pending=false;
    $('rulesDialog').querySelector('.rulesBody').inert=false;
    $('saveRules').disabled=false;
    if(!result||project!==state.project)return status(problem||'工程已变化，请重新打开设置。',true);
    if(focusFile===source.file){base=result.hash;savedText=text;$('source').value=text;sourceChanged();}
    dialog.dataset.changed='0';dialog.close();loadCampaign(true);
  };
  return async next=>{
    if(state.live)return report('请先结束排练，再修改战役结构。',true);
    if(dirty())return report('源文件中还有草稿，请先保存。',true);
    const path=filename[next];
    if(!canEdit(path))return report('工程中没有 '+path,true);
    const loaded=await execute('load',{file:path},'读取战役配置');
    if(!loaded)return;
    try{doc=JSON.parse(loaded.text);}
    catch{return report(path+' 解析失败，先在源文件页检查格式。',true);}
    source=loaded;initial=JSON.stringify(doc);
    label('rulesTitle',path==='flow.json'?'战役设置':focusType(next));
    label('rulesPath',state.project+' / '+path);
    const box=$('ruleTypes');
    box.replaceChildren();
    for(const id of Object.keys(filename).filter(id=>filename[id]===path)){
      const b=button(focusType(id),()=>jump(id),'light');b.dataset.for=id;box.append(b);
    }
    change();dialog.showModal();jump(next);
  };
})();
$('editFlow').onclick=()=>editCampaign('level');
$('editVariables').onclick=()=>editCampaign('variable');
