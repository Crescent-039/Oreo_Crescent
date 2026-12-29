-- Public campaign helpers. The host is the existing campaign plugin. Only
-- authored callbacks and simulation frames drive this bounded scheduler.
local S={}
local radio=Plugin.require("story.radio")
local goals=Plugin.require("story.goals")
local actors=Plugin.require("story.tactics")
local clock=32
local stage,settings,allies,opponent
local tracked,delivered={},{}
local playing,queue,definitions,links,received,groups={},{},{},{},{},{}
local current,clipCount=nil,0
local maxSteps=128
local function valid(id)
    return type(id)=="string" and #id<=48 and id:match("^[a-zA-Z][a-zA-Z0-9._-]*$")~=nil
end
local function unsigned(n,hi)
    return type(n)=="number" and n%1==0 and n>=0 and n<=hi
end
local function frames(seconds)
    assert(unsigned(seconds,36000),"Story time must be whole seconds, or use Story.frames")
    return (seconds*1000+clock-1)//clock
end
local function emit(name,data,skip)
    if #queue>=48 then Plugin.trace("full",#queue) return false end
    queue[#queue+1]={name=name,data=data,skip=skip}
    return true
end
function S.scene(id,fn)
    assert(valid(id) and not definitions[id] and not current and type(fn)=="function","invalid or duplicate scene")
    current={}
    fn(S)
    assert(#current>0,"empty scene "..id)
    definitions[id]=current
    current=nil
end
function S.on(kind,key,scene)
    assert(valid(key) and valid(scene),"invalid event")
    assert(kind=="page" or kind=="cue" or kind=="choice" or kind=="ended" or kind=="signal"
        or kind=="track" or kind=="goal","unknown Story event")
    assert(#links<96,"too many story subscriptions")
    links[#links+1]={kind,key,scene}
end
local function listen(kind,key,data)
    for _,link in ipairs(links) do
        if link[1]==kind and link[2]==key then emit(link[3],data) end
    end
end
local function add(op,a,b,c,d)
    assert(current and #current<maxSteps,"put commands inside a Story.scene, at most 128 per sequence")
    current[#current+1]={op=op,a=a,b=b,c=c,essential=d==true}
end
-- Writes in a scene are ordered with the surrounding commands. Essential
-- state transitions still run when only the presentation is skipped.
S.Campaign=Campaign
queueCampaign=function(fn)
    if not current then return false end
    add("call",fn,nil,nil,true)
    return true
end
function S.play(name)
    if current then add("play",name,nil,nil,true) else return emit(name) end
end
-- Unlike play(), run() and branch() join their child before continuing.
function S.run(name) add("run",name,nil,nil,true) end
function S.branch(predicate,yes,no)
    assert(type(predicate)=="function" and valid(yes) and (not no or valid(no)),"branch expects a predicate and scene names")
    add("branch",predicate,yes,no,true)
end
function S.wait(time) add("sleep",frames(time)) end
function S.frames(n) assert(unsigned(n,1200000),"invalid frame count") add("sleep",n) end
function S.waitUntil(predicate,seconds,onTimeout)
    assert(type(predicate)=="function" or valid(predicate),"expected a signal name or condition")
    assert(onTimeout==nil or valid(onTimeout),"timeout must name a scene")
    add("until",predicate,frames(seconds or 60),onTimeout)
end
function S.parallel(...)
    local tasks={...}
    assert(#tasks>=1 and #tasks<=8,"expected 1 to 8 parallel sequences")
    local parent=current
    for i,fn in ipairs(tasks) do
        current={}
        fn(S)
        tasks[i]=current
    end
    current=parent
    add("parallel",tasks,nil,nil,true)
end
function S.call(fn,mustRun)
    assert(type(fn)=="function")
    add("call",fn,nil,nil,mustRun)
end
function S.finish(won)
    assert(type(won)=="boolean","finish expects true or false")
    add("finish",won,nil,nil,true)
end
function S.say(node,interrupt) add("say",node,interrupt==true) end
function S.bubble(id,role,priority) add("bubble",id,role,priority or 4) end
function S.camera(location,speed) add("camera",location,speed or 0) end
function S.shot(name) add("shot",name) end
function S.weather(name) add("shot",name) end
function S.track(name) add("track",name) end
function S.spawn(name) add("spawn",name,nil,nil,true) end
function Campaign.deploy(key,name)
    assert(type(Campaign.get(key))=="number","deploy requires a count")
    add("spawn",name,key,nil,true)
end
function Campaign.keep(key,name)
    assert(type(Campaign.get(key))=="number","keep requires a count")
    add("keep",name,key,nil,true)
end
function S.move(name,target) add("move",name,target,nil,true) end
function S.objective(id,op,value) add("goal",id,op or "start",value,true) end
function S.mark(id,show) add("mark",id,show~=false,nil,true) end
function S.set(name,value) add("set",name,value,nil,true) end
function S.signal(name) add("signal",name,nil,nil,true) end
function S.get(name) return radio.get(name) end
function S.actor(id) return actors.unit(id) end
function S.goal(id) return goals.get(id) end
function S.alive(group)
    local n=0
    for _,unit in ipairs(groups[group] or {}) do
        if (vera.get(unit,"Health") or 0)>0 then n=n+1 end
    end
    return n
end
function S.members(name)
    local result={}
    for i,id in ipairs(groups[name] or {}) do result[i]=id end
    return result
end
local function point(name)
    local n=type(name)=="number" and name or (settings.locations or {})[name]
    assert(unsigned(n,2147483647),"unknown waypoint "..tostring(name))
    return vera.waypoint(n)
end
local function spawn(name,limit)
    local group=assert((settings.groups or {})[name],"unknown group "..name)
    local refs={}
    for i,unit in ipairs(group) do
        if limit and i>limit then break end
        local side=unit.side=="enemy" and opponent or allies
        local cell=assert(vera.get(point(unit.at),"Cell"),"spawn outside map")
        local id=Mode.spawn(assert(side,"unknown spawn side"),unit.type,cell)
        if id and id>0 then
            refs[#refs+1]=id
            if unit.role then actors.bind{id=unit.role,unit=id} end
        end
    end
    groups[name]=refs
    View.set("spawned",#refs)
    Plugin.trace("spawn",#refs)
end
local function move(name,destination)
    local refs=groups[name] or {actors.unit(name)}
    local at=assert(vera.get(point(destination),"Cell"),"move outside map")
    for _,id in ipairs(refs) do
        if (vera.get(id,"Health") or 0)>0 then vera.action("SetMission",id,{arg=2,cell=at}) end
    end
end
local function shot(name)
    local index=assert(settings.scenes[name],"undefined shot "..name)
    clipCount=clipCount%100000+1
    View.set("shotStart",vera.frame())
    View.set("shotToken",clipCount*512+index)
end
local function receive(e)
    local name,t=e.name,vera.frame()
    if delivered[name]==t then return end
    -- Tactics and radio may forward the same cue in the same frame.
    delivered[name],received[name]=t,t
    listen("signal",name,{name=name,frame=t})
end
local function signal(name)
    assert(valid(name),"invalid signal")
    radio.signal(name)
    actors.signal(name)
    receive{name=name}
end
local function execute(a,task)
    local event=task.event
    local op,x,y,z=a.op,a.a,a.b,a.c
    if op=="camera" then
        vera.action(y==0 and "JumpCamera" or "CenterCamera",point(x),{value=y})
    elseif op=="shot" then shot(x) task.clip=clipCount
    elseif op=="bubble" then radio.say{id=x,actor=y and actors.unit(y),priority=z}
    elseif op=="goal" then goals.change{id=x,op=y,value=z}
    elseif op=="track" then
        if actors.play(x) then
            tracked[x]=task
            task.tracks=task.tracks or {}
            task.tracks[#task.tracks+1]=x
        end
    elseif op=="mark" then actors.show{id=x,show=y}
    elseif op=="set" then radio.set{var=x,value=y}
    elseif op=="signal" then signal(x)
    elseif op=="spawn" then spawn(x,y and Campaign.get(y))
    elseif op=="keep" then Campaign.set(y,S.alive(x))
    elseif op=="move" then move(x,y)
    elseif op=="call" then x(event)
    elseif op=="play" then emit(x,event,task.skip)
    elseif op=="cancel" then S.cancel(x)
    elseif op=="skip" then S.skip(x)
    elseif op=="finish" then Mode.finish(x and allies or opponent)
    else error("unknown story action "..op) end
end
local function detach(r)
    if r.subscribed and radio.status().scene==r.steps[r.i].a then radio.interrupt() end
    for _,child in ipairs(r.children or {}) do detach(child) end
end
local function clean(task)
    if task.cleaned then return end
    task.cleaned=true
    detach(task.root)
    if task.clip and task.clip==clipCount then
        clipCount=clipCount%100000+1
        View.set("shotToken",clipCount*512)
    end
    for _,id in ipairs(task.tracks or {}) do
        if tracked[id]==task then actors.cancel(id) end
    end
end
local function runner(rows)
    return {steps=rows,i=1}
end
local function tick(r,t,task,budget,level)
    assert(level<=6,"story parallel nesting exceeds 6")
    while r.i<=#r.steps do
        if task.cancel then return true end
        if budget.left<=0 then return false end
        -- A long wait is charged once. An early parallel lane cannot starve
        -- later lanes by repeatedly consuming the whole frame's budget.
        if not r.entered then
            r.entered=true
            budget.left=budget.left-1
        end
        local a=r.steps[r.i]
        if task.skip and not a.essential then
            -- Active presentation work was detached once by clean().
        elseif a.op=="sleep" then
            r.deadline=r.deadline or t+a.a
            if t<r.deadline then return false end
        elseif a.op=="until" then
            r.deadline=r.deadline or t+a.b
            local pass
            if type(a.a)=="function" then pass=a.a(task.event)
            else
                pass=received[a.a]
                if pass then budget.consumed[a.a]=pass end
            end
            if not pass then
                if t<r.deadline then return false end
                Plugin.trace("timeout",r.i)
                r.i=#r.steps+1
                if a.c then emit(a.c,task.event) end
                return true
            end
        elseif a.op=="say" then
            if not r.subscribed then
                if a.b then
                    if not radio.interrupt(a.a) then return false end
                elseif radio.status().busy or not radio.play(a.a) then return false end
                r.subscribed=true
            end
            if radio.status().scene==a.a then return false end
        elseif a.op=="parallel" or a.op=="run" or a.op=="branch" then
            if not r.children then
                r.children={}
                if a.op=="parallel" then
                    for i,steps in ipairs(a.a) do r.children[i]=runner(steps) end
                else
                    local scene=a.a
                    if a.op=="branch" then
                        if a.a(task.event) then scene=a.b else scene=a.c end
                    end
                    if scene then r.children[1]=runner(definitions[scene]) end
                end
            end
            local done=true
            for _,child in ipairs(r.children) do
                if not tick(child,t,task,budget,level+1) then done=false end
            end
            if not done then return false end
        else
            execute(a,task)
        end
        r.i=r.i+1
        r.deadline,r.children,r.subscribed,r.entered=nil,nil,nil,nil
    end
    return true
end
local function update(t)
    local ready=queue
    queue={}
    for _,req in ipairs(ready) do
        local steps=assert(definitions[req.name],"undefined scene "..req.name)
        if #playing<16 then
            playing[#playing+1]={name=req.name,root=runner(steps),event=req.data,skip=req.skip}
        else queue[#queue+1]=req end
    end
    local budget={left=24,consumed={}}
    local left={}
    for _,task in ipairs(playing) do
        if task.cancel or task.skip then clean(task) end
        if not task.cancel and not tick(task.root,t,task,budget,0) then left[#left+1]=task end
        if task.cancel then clean(task) end
    end
    if #playing~=#left or #ready>0 then View.set("tasks",#left) end
    playing=left
    -- All lanes already waiting for the signal see the same release.
    for name,version in pairs(budget.consumed) do
        if received[name]==version then received[name]=nil end
    end
end
function S.cancel(name)
    if current then add("cancel",name,nil,nil,true) return end
    for _,v in ipairs(playing) do if not name or v.name==name then v.cancel=true end end
    local left={}
    for _,v in ipairs(queue) do if name and v.name~=name then left[#left+1]=v end end
    queue=left
end
function S.skip(name)
    if current then add("skip",name,nil,nil,true) return end
    for _,v in ipairs(queue) do if not name or v.name==name then v.skip=true end end
    for _,v in ipairs(playing) do if not name or v.name==name then v.skip=true end end
end
local function validate(seq,level,refs)
    assert(level<=6,"parallel nesting exceeds 6")
    local width=1
    for _,a in ipairs(seq) do
        local op,x,y,z=a.op,a.a,a.b,a.c
        if op=="parallel" then
            local lanes=0
            for _,child in ipairs(x) do lanes=lanes+validate(child,level+1,refs) end
            assert(lanes<=16,"at most 16 concurrent branches in a scene")
            if lanes>width then width=lanes end
        elseif op=="run" or op=="branch" then
            local names=op=="run" and {x} or {y,z}
            for _,child in ipairs(names) do
                assert(definitions[child],"unknown scene "..tostring(child))
                local size=validate(definitions[child],level+1,refs)
                if size>width then width=size end
            end
        elseif op=="play" then assert(definitions[x],"unknown scene "..tostring(x))
        elseif (op=="cancel" or op=="skip") and x then assert(definitions[x],"unknown scene "..tostring(x))
        elseif op=="until" and z then assert(definitions[z],"unknown timeout scene "..z)
        elseif op=="say" then assert(radio.hasPage(x),"unknown dialogue "..tostring(x))
        elseif op=="shot" then assert(settings.scenes[x],"unknown shot "..tostring(x))
        elseif op=="bubble" then
            assert(radio.hasBubble(x) and unsigned(z,9),"unknown bubble or bad priority "..tostring(x))
            if y then assert(refs.roles[y],"unknown speaker "..tostring(y)) end
        elseif op=="track" then assert(refs.tracks[x],"unknown track "..tostring(x))
        elseif op=="set" then
            assert(valid(x) and type(y)=="number" and y%1==0 and y>=-2147483647 and y<=2147483647,"invalid variable or value")
        elseif op=="mark" then assert(refs.marks[x],"unknown or objective-owned marker "..tostring(x))
        elseif op=="spawn" or op=="keep" then assert((settings.groups or {})[x],"unknown group "..tostring(x))
        elseif op=="goal" then
            assert(goals.has(x),"unknown objective "..tostring(x))
            assert(y=="start" or y=="restart" or y=="hide" or y=="failed" or y=="done"
                or ((y=="set" or y=="add") and type(z)=="number" and z%1==0),"bad objective operation "..tostring(y))
        elseif op=="signal" then assert(valid(x),"invalid signal")
        elseif op=="move" or op=="camera" then
            local at=op=="move" and y or x
            assert(unsigned(at,2147483647) or (settings.locations or {})[at],"unknown location "..tostring(at))
            if op=="move" then assert(refs.roles[x] or (settings.groups or {})[x],"unknown actor or group "..tostring(x))
            else assert(unsigned(y,4),"camera speed must be 0..4") end
        end
    end
    return width
end
function S.install(common,modules)
    local profile=chapterFlow
    stage,settings=chapterID,chapter
    S.profile=profile or {}
    S.stage=stage
    S.difficulty=profile and profile.difficulty or "normal"
    clock=Plugin.data("storyTickMs") or 32
    common(S)
    if modules[stage] then modules[stage](S) end
    for _,name in ipairs(settings.commands or {}) do assert(definitions[name],"unknown command "..name) end
    if settings.startup then assert(definitions[settings.startup],"unknown startup scene "..settings.startup) end
    for name,seq in pairs(definitions) do validate(seq,0,settings.refs) end
    for _,row in ipairs(links) do assert(definitions[row[3]],"unknown scene "..row[3]) end
    Events.listen("story.radio","signal",receive)
    Events.listen("story.tactics","signal",receive)
    Events.listen("story.radio","page",function(e) listen("page",e.id,e) end)
    Events.listen("story.radio","cue",function(e) if not e.skipped then listen("cue",e.name,e) end end)
    Events.listen("story.radio","choice",function(e) listen("choice",e.id,e) end)
    Events.listen("story.radio","ended",function(e) listen("ended",e.scene,e) end)
    Events.listen("story.tactics","finished",function(e) tracked[e.id]=nil listen("track",e.id,e) end)
    Events.listen("story.goals","changed",function(e) listen("goal",e.id,e) end)
    local start,each=on_start,on_frame
    function on_start(t)
        publishCampaign()
        if start then start(t) end
        allies=vera.humans()[1]
        opponent=chapterEnemy()
        if settings.startup then emit(settings.startup) end
    end
    function on_frame(t)
        if each then each(t) end
        if #queue>0 or #playing>0 then update(t) end
    end
end
return S
