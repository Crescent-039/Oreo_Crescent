-- Synchronized dialogue graph. Only the director's seat can issue an intent.
-- The HUD has no write access to flags, timers, queues or battlefield effects.
local book=assert(Plugin.data("hud"),"Radio requires game.json / hud")
local nodes,cast=book.nodes,book.cast
local ids,flags,signals,queue,history={},{},{},{},{}
local director,current,scene,due,ticket=nil,0,nil,0,0
local running,auto=false,book.auto==true
local continuation
local bubbles,phrases,subjects=book.bubbles or {},{},{}
local voiceFiles={}
for _,file in ipairs(Plugin.data("files") or {}) do voiceFiles[file]=true end
local function key(s)
    return type(s)=="string" and #s<=48 and s:match("^[A-Za-z][%w_.%-]*$")~=nil
end
local function int(x,min,max)
    return type(x)=="number" and x%1==0 and x>=min and x<=max
end
local function label(s,limit)
    return type(s)=="string" and #s>0 and #s<=512 and (utf8.len(s) or 1000)<=limit
end
local function index(id)
    return assert(ids[id],"unknown story node: "..tostring(id))
end
local function flag(name,value)
    assert(key(name) and int(value,-2147483647,2147483647),"invalid story variable")
    flags[name]=value
end
local function validate()
    assert(type(nodes)=="table" and #nodes>0 and #nodes<=512,"expected 1..512 nodes")
    assert(int(book.typingMs or 40,0,150) and int(book.frameMs or 32,1,1000),"bad story clock")
    assert(book.auto==nil or type(book.auto)=="boolean","bad auto option")
    assert(type(bubbles)=="table" and #bubbles<=128,"expected up to 128 battlefield lines")
    for i,b in ipairs(bubbles) do
        assert(key(b.id) and not phrases[b.id],"duplicate or invalid bubble at "..i)
        assert(label(b.text,48) and b.text:match("%S") and not b.text:match("%c"),"bad bubble text at "..b.id)
        assert(not b.speaker or (label(b.speaker,10) and not b.speaker:match("%c")),"bad bubble speaker at "..b.id)
        assert(not b.color or b.color:match("^#%x%x%x%x%x%x$"),"bad bubble color at "..b.id)
        assert(int(b.frames or 100,1,5400) and int(b.lift or 0,0,180),"bad bubble duration or lift at "..b.id)
        assert((b.waypoint==nil and int(b.subject,1,4)) or (b.subject==nil and int(b.waypoint,0,2147483647)),
               "bubble needs one subject or waypoint at "..b.id)
        phrases[b.id]=i
    end
    local count=0
    for id,c in pairs(cast) do
        count=count+1
        assert(key(id) and label(c.name,6) and label(c.role,16),"invalid speaker "..id)
        assert(not c.color or c.color:match("^#%x%x%x%x%x%x$"),"bad speaker color "..id)
        assert(not c.portrait or key(c.portrait),"bad portrait id "..id)
    end
    assert(count>=1 and count<=12,"expected 1..12 speakers")
    for i,n in ipairs(nodes) do
        assert(key(n.id) and not ids[n.id],"bad or duplicate story node at "..i)
        ids[n.id]=i
    end
    for _,n in ipairs(nodes) do
        local op=n.op
        if n.bubble then
            assert(phrases[n.bubble] and (op=="line" or op=="choice" or op=="cue" or op=="pause")
                and (not n.shot or n.shot.mode~="movie"),
                   "missing bubble or invalid bubble trigger at "..n.id)
        end
        if n.voice then
            assert((op=="line" or op=="choice") and voiceFiles[n.voice] and n.voice:lower():match("%.wav$"),"missing WAV declaration at "..n.id)
        end
        assert(n.required==nil or type(n.required)=="boolean","bad required flag at "..n.id)
        if n.camera then
            assert(op=="line" or op=="card" or op=="choice","camera requires visible node at "..n.id)
            local shot=n.camera
            assert(int(shot.waypoint,0,2147483647) and (not shot.speed or int(shot.speed,0,4)),
                "invalid camera at "..n.id)
        end
        if n.shot then
            local s=n.shot
            assert(not n.camera and (op=="line" or op=="card" or op=="choice"),"duplicate or invisible shot at "..n.id)
            assert(s.mode=="radio" or s.mode=="guide" or (s.mode=="movie" and op~="choice"),"bad shot mode at "..n.id)
            local length=s.frames or n.frames or 90
            assert(int(length,1,5400) and not (s.mode=="radio" and s.camera),"bad shot at "..n.id)
            for _,track in ipairs({"camera","weather"}) do
                local keys=s[track]
                if keys then
                    assert(int(#keys,1,64) and keys[1].at==0,"expected 1..64 keys from frame zero at "..n.id)
                    local last=-1
                    for _,k in ipairs(keys) do
                        assert(int(k.at,last+1,length),"invalid key time at "..n.id)
                        last=k.at
                        if track=="camera" then
                            assert(int(k.waypoint,0,2147483647) and (not k.subject or int(k.subject,1,4)),"invalid subject or waypoint at "..n.id)
                        elseif k.sky then
                            assert(key(k.sky) and book.skies and book.skies[k.sky],"unknown sky at "..n.id)
                        end
                    end
                end
            end
        end
        if op~="choice" and op~="end" then index(n.next) end
        if op=="line" or op=="choice" then
            assert(cast[n.who] and label(n.text,60),"invalid speaker or dialogue at "..n.id)
            if op=="choice" then
                assert(#n.options>=2 and #n.options<=3,"expected 2..3 choices at "..n.id)
                for _,o in ipairs(n.options) do
                    assert(label(o.text,#n.options==3 and 7 or 10),"bad option at "..n.id)
                    index(o.to)
                end
                if n.frames then
                    assert(int(n.frames,1,54000) and int(n.default,1,#n.options),"timed choice needs a default at "..n.id)
                end
            else
                assert(int(n.frames or 90,1,54000),"bad line duration at "..n.id)
            end
        elseif op=="card" then
            assert(label(n.title,14) and label(n.text,23) and label(n.caption,18) and int(n.frames,1,54000),"invalid title card at "..n.id)
        elseif op=="cue" then
            assert(key(n.name),"bad cue at "..n.id)
        elseif op=="set" or op=="branch" then
            assert(key(n.var) and int(n.value,-2147483647,2147483647),"bad flag at "..n.id)
            if op=="branch" then index(n.otherwise) end
        elseif op=="pause" then
            assert(int(n.frames,1,54000),"bad pause at "..n.id)
        elseif op=="await" then
            assert(key(n.signal),"bad signal at "..n.id)
            if n.frames then
                assert(int(n.frames,1,54000),"bad timeout at "..n.id)
                index(n.timeout)
            end
        else
            assert(op=="end","unknown operation at "..n.id)
        end
    end
    for name,value in pairs(book.flags or {}) do flag(name,value) end
    index(book.start)
end
validate()

-- Four simultaneous speakers. Snapshot the actual actor with each phrase:
-- changing a camera subject later must not move words to a different unit.
-- Timings are simulation frames, independent of camera, UI rate and saves.
local channels,serial={},0
local function bubble(id)
    if id=="" then
        for i=1,4 do
            if channels[i] then
                View.set("phrase"..i,0)
                View.set("actor"..i,0)
                channels[i]=nil
            end
        end
    else
        local index=phrases[id]
        if not index then return false end
        local b=bubbles[index]
        local actor=subjects[b.subject] or 0
        if b.subject and actor==0 then return false end
        local now,slot=vera.frame(),1
        for i=1,4 do
            local old=channels[i]
            if old and (old.index==index or (old.actor==actor and old.point==b.waypoint)) then
                slot=i
                break
            end
            if not old or (channels[slot] and old.expiry<channels[slot].expiry) then slot=i end
        end
        channels[slot]={actor=actor,point=b.waypoint,index=index,expiry=now+(b.frames or 100)}
        View.set("phrase"..slot,index)
        View.set("said"..slot,now)
        View.set("actor"..slot,actor)
    end
    serial=serial%2147483646+1
    View.set("chatter",serial)
    return true
end
Plugin.provide("bubble",bubble)

local function record(i,option)
    -- Last six spoken lines and decisions are part of the replicated view.
    table.insert(history,1,i*4+(option or 0))
    if #history>6 then table.remove(history) end
end
local function show(i)
    local n=nodes[i]
    if n and n.op~="card" then record(i) end
    for j,v in ipairs(history) do View.set("log"..j,v) end
    ticket=ticket%268435454+1
    View.set("started",vera.frame())
    View.set("serial",ticket)
    View.set("page",i)
    View.set("endTick",n and (n.op=="choice" or n.op=="card") and due or 0)
    View.set("timed",n and n.op=="choice" and n.frames and 1 or 0)
    View.set("active",i>0 and 1 or 0)
    if n then
        if n.camera and not (n.shot and n.shot.camera) then
            local path=n.camera
            local point=vera.waypoint(path.waypoint)
            local _,rc=vera.action(path.speed and "CenterCamera" or "JumpCamera",point,{value=path.speed or 0})
            if rc~=0 then Plugin.trace("missingShot",path.waypoint) end
        end
        if n.bubble then bubble(n.bubble) end
        Plugin.trace("page",i)
        Events.emit("page",{id=n.id,scene=scene,who=n.who,serial=ticket})
    end
end
local function endScene(reason)
    local finished=scene
    current,scene,due,continuation=0,nil,0,nil
    show(0)
    if finished then Events.emit("ended",{scene=finished,reason=reason}) end
end
-- Transitions occur on simulation frames. Cue handlers can safely post
-- signals or enqueue scenes without a recursive traversal of the graph.
local function advance(id,skip,total)
    assert(not running,"recursive playback")
    running=true
    local now=vera.frame()
    -- Budget long fast-forwards in bounded slices, with a separate loop fuse.
    -- Never run a new user command against the next half-installed page.
    total=total or 0
    for step=1,17 do
        if not id then
            if #queue==0 then running=false return end
            scene=table.remove(queue,1)
            id=scene
            skip=false
        end
        if step==17 then
            continuation={id=id,skip=skip,total=total}
            -- Clear the page just once. Internal slices are not new pages
            -- and must not consume command serials or overwrite the log.
            if total==16 then
                View.set("page",0)
                View.set("endTick",0)
                View.set("timed",0)
                View.set("active",0)
            end
            running=false
            return
        end
        total=total+1
        assert(total<=2048,"story transition loop at "..id)
        current,due=index(id),0
        local n=nodes[current]
        local op=n.op
        id=n.next
        if op=="choice" or ((op=="line" or op=="card") and (not skip or n.required)) then
            due=now+(n.frames or 90)
            if op=="choice" and not n.frames then due=0 end
            show(current)
            running=false
            return
        elseif op=="line" then
            record(current)
        elseif op=="set" then
            flag(n.var,n.value)
        elseif op=="branch" then
            if (flags[n.var] or 0)~=n.value then id=n.otherwise end
        elseif op=="cue" then
            if n.bubble and not skip then bubble(n.bubble) end
            Events.emit("cue",{name=n.name,data=n.data,id=n.id,scene=scene,frame=now,skipped=skip==true})
        elseif op=="await" then
            if not signals[n.signal] then
                if n.frames then due=now+n.frames end
                show(0)
                running=false
                return
            end
            signals[n.signal]=nil
        elseif op=="pause" then
            if not skip or n.required then
                if n.bubble then bubble(n.bubble) end
                due=now+n.frames
                show(0)
                running=false
                return
            end
        elseif op=="end" then
            endScene("complete")
            id=nil
        end
    end
end
local function choose(n,slot)
    running=true
    local option=n.options[slot]
    record(current,slot)
    Events.emit("choice",{scene=scene,id=n.id,slot=slot,to=option.to})
    running=false
    advance(option.to,false)
end
local function permitted(e)
    return not continuation and e.sender==director and e.arg//8==ticket and current>0 and not running
end
Commands.register("read",{min=8,max=2147483647},function(e)
    if not permitted(e) then return false end
    local n,action=nodes[current],e.arg%8
    if n.op=="choice" then
        if not n.options[action] then return false end
        choose(n,action)
    elseif n.op=="card" and not n.required and (action==0 or action==4) then
        advance(n.next,action==4)
    elseif n.op=="line" and (action==0 or (action==4 and not n.required)) then
        advance(n.next,action==4)
    else
        return false
    end
end)
Commands.register("auto",{min=8,max=2147483647},function(e)
    if not permitted(e) or nodes[current].op~="line" or e.arg%8>1 then return false end
    auto=e.arg%8==1
    View.set("automatic",auto and 1 or 0)
    if auto then due=vera.frame()+(nodes[current].frames or 90) end
end)
Plugin.provide("play",function(id)
    id=id or book.start
    index(id)
    if #queue>=16 then return false end
    queue[#queue+1]=id
    if not running and current==0 and not continuation then advance() end
    return true
end)
Plugin.provide("interrupt",function(id)
    if running then return false end
    if id then index(id) end
    running=true
    queue={}
    if #bubbles>0 then bubble("") end
    endScene("interrupted")
    running=false
    if id then table.insert(queue,1,id) end
    advance()
    return true
end)
Plugin.provide("subject",function(binding)
    assert(int(binding.slot,1,4) and int(binding.unit,0,0x7fffffff),"invalid shot subject")
    subjects[binding.slot]=binding.unit
    View.set("subject"..binding.slot,binding.unit)
    return true
end)
Plugin.provide("signal",function(name)
    assert(key(name),"invalid signal")
    signals[name]=true
    return true
end)
Plugin.provide("set",function(arg) flag(arg.var,arg.value) return true end)
Plugin.provide("get",function(name) return flags[name] or 0 end)
Plugin.provide("status",function()
    return {node=current>0 and nodes[current].id or "",scene=scene or "",serial=ticket,busy=current>0,queued=#queue}
end)
function on_start()
    director=assert(vera.humans()[1],"story needs a human director")
    View.set("director",1,director)
    View.set("automatic",auto and 1 or 0)
end
function on_frame(t)
    if continuation then
        local pending=continuation
        continuation=nil
        advance(pending.id,pending.skip,pending.total)
        return
    end
    local n=nodes[current]
    if not n then return end
    if n.op=="await" and signals[n.signal] then
        signals[n.signal]=nil
        advance(n.next,false)
    elseif due>0 and t>=due then
        if n.op=="pause" or n.op=="card" or (n.op=="line" and auto) then advance(n.next,false)
        elseif n.op=="choice" then choose(n,n.default)
        elseif n.op=="await" then advance(n.timeout,false) end
    end
end
