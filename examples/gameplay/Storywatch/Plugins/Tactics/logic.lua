-- Reusable mission direction. One sheet is selected by the campaign stage.
-- Definitions are immutable. Only named actors are sampled, in source order.
-- No draw status, camera or frame pacing can influence these decisions.
local radio=Plugin.require("story.radio")
local goals=Plugin.require("story.goals")
-- Select only the current sheet. A long campaign can exceed the SDK copy
-- limit even if each individual map is well within its budget.
local current,board,book
local actor,tracks,zones,byEvent,predicates,points
local active,locks,pending,mask,closed={},{},{},0,true
local stats,states,bindings
local function key(id)
    return type(id)=="string" and #id<=48 and id:match("^[A-Za-z][%w_.%-]*$")~=nil
end
local function number(v,lo,hi)
    return type(v)=="number" and v%1==0 and v>=lo and v<=hi
end
local function array(a,lo,hi)
    if type(a)~="table" or #a<lo or #a>hi then return false end
    local n=0
    for i in pairs(a) do if not number(i,1,#a) then return false end n=n+1 end
    return n==#a
end
local function unique(rows,cap)
    assert(array(rows,0,cap),"too many or malformed stage records")
    local result={}
    for i,v in ipairs(rows) do
        assert(type(v)=="table" and key(v.id) and not result[v.id],"bad or duplicate stage id at "..i)
        result[v.id]=i
    end
    return result
end
local sheetsById={}
for i=1,129 do
    local id=Plugin.dataAt{"hud","sheets",i,"id"}
    if id==nil then break end
    assert(i<=128 and key(id) and not sheetsById[id],"invalid or duplicate stage")
    sheetsById[id]=i
end
local function point(id)
    assert(number(id,0,2147483647),"invalid stage waypoint")
    if not points[id] then
        local c=vera.get(vera.waypoint(id),"Cell")
        local x,y=vera.cell_xy(c or 0)
        assert(x and y,"missing stage waypoint "..id)
        points[id]={x=x,y=y,cell=c}
    end
    return points[id]
end
local function live(id)
    return id and id>0 and (vera.get(id,"Health") or 0)>0
end
local function valid(role)
    return role and live(role.unit) and vera.get(role.unit,"Owner")==role.owner
end
local function bind(r)
    local a=assert(actor[r.id],"undeclared actor")
    local id=r.unit
    if not number(id,0,0x7fffffff) or (id~=0 and not live(id)) then return false end
    if a.unit==id and (id==0 or valid(a)) then return true end
    if id~=0 and bindings[id] and bindings[id]~=r.id then return false end
    if a.unit>0 then bindings[a.unit]=nil radio.withdrawActor(a.unit) end
    if id>0 then bindings[id]=r.id end
    a.baseline=id>0 and vera.get(id,"Health") or nil
    a.unit,a.owner=id,id>0 and vera.get(id,"Owner") or nil
    a.generation=a.generation+1
    return true
end

-- The same points define both the visual footprint and logical trigger.
-- A box includes both corner cells, a circle measures centre to centre.
local function within(g,cell)
    local x,y=vera.cell_xy(cell or 0)
    if not x or not y then return false end
    local p=points[g.points[1]]
    if g.kind=="circle" then
        local dx,dy=x-p.x,y-p.y
        return dx*dx+dy*dy<=g.radius*g.radius
    end
    local q=points[g.points[2]]
    return (x-p.x)*(x-q.x)<=0 and (y-p.y)*(y-q.y)<=0
end
local function layer(i,on)
    if closed then return end
    local bit=1<<(i-1)
    local nextMask=on and (mask|bit) or (mask&~bit)
    if nextMask~=mask then
        mask=nextMask
        View.set("layers",mask)
    end
end
local function syncGoal(id,state)
    for i,g in ipairs(board.marks) do
        if g.goal==id then layer(i,state=="active" and not g.triggerOnly) end
    end
end
local moveOp={move=true,retreat=true,assault=true}
local patterns={point=true,column=true,rank=true,diagonal=true,wedge=true}
local function checkMark(g)
    local isCircle,isRoute=g.kind=="circle",g.kind=="route"
    assert(isCircle or isRoute or g.kind=="box","unknown guide kind")
    assert(array(g.points,isCircle and 1 or 2,isRoute and 16 or (isCircle and 1 or 2)),"bad points for "..g.id)
    assert((isCircle and number(g.radius,1,24)) or (not isCircle and g.radius==nil),"bad guide radius")
    assert(type(g.color)=="string" and g.color:match("^#%x%x%x%x%x%x$"),"bad guide color")
    assert(number(g.opacity or 100,1,100) and (g.animated==nil or type(g.animated)=="boolean"),"bad guide style")
    assert(not g.goal or goals.has(g.goal),"unknown goal for "..g.id)
    assert((g.initial==nil or type(g.initial)=="boolean") and (g.triggerOnly==nil or type(g.triggerOnly)=="boolean"),"invalid guide mode")
    assert(not (g.goal and g.initial) and not (g.triggerOnly and (isRoute or g.goal or g.initial)),"ambiguous guide mode")
    for i,k in ipairs(g.points) do
        local a=point(k)
        if i>1 then
            local b=point(g.points[i-1])
            assert(a.cell~=b.cell,"duplicate adjoining waypoint at "..g.id)
            if not isRoute then
                local dx,dy=a.x-b.x,a.y-b.y
                assert(dx*dx<2304 and dy*dy<2304,"box exceeds 48 cells")
            end
        end
    end
end
local function checkTrack(v)
    assert(array(v.actors,1,8) and array(v.steps,1,32),"bad cast or steps at "..v.id)
    local set={}
    for _,name in ipairs(v.actors) do
        assert(actor[name] and not set[name],"missing or repeated actor in "..v.id)
        set[name]=true
    end
    for _,s in ipairs(v.steps) do
        if moveOp[s.op] then
            point(s.to)
            assert(patterns[s.form or "point"] and number(s.spacing or 1,1,5),"invalid formation")
            assert(number(s.range or 1,0,8) and number(s.timeout or 900,1,18000)
                   and number(s.retry or 90,0,900),"bad movement bounds")
        elseif s.op=="turn" then assert(number(s.dir,0,255),"invalid body facing")
        elseif s.op=="attack" then assert(actor[s.target] and not set[s.target],"bad attack target")
        elseif s.op=="wait" then assert(number(s.frames,1,18000),"bad wait")
        elseif s.op=="signal" then assert(key(s.key),"bad signal")
        else assert(s.op=="guard","unknown actor action "..tostring(s.op)) end
    end
end
local sensor={enter=true,leave=true,hurt=true,lost=true,near=true,low=true}
local named={signal=true,page=true,cue=true,active=true,done=true,failed=true,complete=true,abort=true}
local function checkEvent(r)
    if sensor[r.on] then
        assert(actor[r.actor],"missing event actor at "..r.id)
        if r.on=="enter" or r.on=="leave" then
            local g=board.marks[zones[r.zone]]
            assert(g and g.kind~="route","area trigger needs a circle or box")
        elseif r.on=="low" then assert(number(r.percent,1,99),"invalid health percentage")
        elseif r.on=="near" then
            assert(actor[r.target] and r.target~=r.actor and number(r.range,1,48),"bad proximity test")
        end
    elseif named[r.on] then
        assert(key(r.key),"missing trigger name at "..r.id)
        if r.on=="active" or r.on=="done" or r.on=="failed" then assert(goals.has(r.key),"missing goal") end
        if r.on=="complete" or r.on=="abort" then assert(tracks[r.key],"missing track") end
    else assert(r.on=="start","unknown event at "..r.id) end
    assert(not r.goal or goals.has(r.goal),"unknown required goal")
    assert(r.say or r.track or r.mark,"empty reaction at "..r.id)
    assert(not r.say or radio.hasBubble(r.say),"unknown speech at "..r.id)
    assert(not r.speaker or (r.say and actor[r.speaker] and radio.mobile(r.say)),"speaker needs a unit line")
    assert(not r.track or tracks[r.track],"unknown track")
    if r.mark then
        local g=board.marks[zones[r.mark]]
        assert(g and not g.goal and not g.triggerOnly and type(r.show)=="boolean","only manual guides can be switched")
    end
    assert(number(r.delay or 0,0,18000) and number(r.cooldown or 0,0,18000) and number(r.times or 1,1,99),"bad trigger timing")
    assert(number(r.priority or 4,1,9) and number(r.ttl or 120,1,1800),"bad speech policy")
end

-- Keep one due item per rule, even during bursts. A round of actions cannot
-- recursively trigger itself. Requests generated during the round wait a tick.
local function schedule(row)
    local r=row.def
    local t=vera.frame()
    if row.remaining==0 or row.due or t<row.available or (r.goal and states[r.goal]~="active") then return end
    row.due=t+(r.delay or 0)
    row.binding=r.actor and actor[r.actor].generation
    row.talker=r.speaker and actor[r.speaker].generation
    row.neighbor=r.target and actor[r.target].generation
    pending[#pending+1]=row
end
local function notify(kind,name)
    if closed then return end
    local group=byEvent[kind.."/"..(name or "")]
    if group then for _,row in ipairs(group) do schedule(row) end end
end
local function retire(i,why)
    local job=active[i]
    if not job then return false end
    active[i]=nil
    for _,role in ipairs(job.def.actors) do
        if locks[role]==i then locks[role]=nil end
    end
    local kind=why and "abort" or "complete"
    stats[kind]=stats[kind]+1
    Plugin.trace(kind,i)
    notify(kind,job.def.id)
    Events.emit("finished",{id=job.def.id,stage=board.id,reason=why or "done",step=job.step,frame=vera.frame()})
    return true
end
local function destination(s,i,n)
    local p,space=points[s.to],s.spacing or 1
    local dx,dy=0,0
    if s.form=="rank" then dy=i-1
    elseif s.form=="column" then dx=i-1
    elseif s.form=="diagonal" then dx=i-(n+1)//2 dy=dx
    elseif s.form=="wedge" then
        dx=i//2
        dy=(i%2==0 and -1 or 1)*dx
    end
    local x,y=p.x+dx*space,p.y+dy*space
    local cell=vera.cell(x,y)
    if not cell or cell<0 or not vera.get(cell,"LandType") then return nil end
    return {x=x,y=y,cell=cell}
end
local function tick(i,t)
    local job=active[i]
    if not job or job.updated==t then return end
    job.updated=t
    local v=job.def
    local s=v.steps[job.step]
    local moving=moveOp[s.op]
    local first=not job.since
    if first then
        job.since=t
        job.dest={}
        if s.op=="attack" and not valid(actor[s.target]) then retire(i,"target") return end
    end
    local dt=t-job.since
    local arrived,liveCount=true,0
    for ix,name in ipairs(v.actors) do
        local a=actor[name]
        if a.generation==job.versions[ix] and valid(a) then
            liveCount=liveCount+1
            local id=a.unit
            local cmd,params
            if moving then
                if first then job.dest[ix]=destination(s,ix,#v.actors) end
                local p=job.dest[ix]
                if not p then retire(i,"outside") return end
                local x,y=vera.cell_xy(vera.get(id,"Cell") or 0)
                local d=s.range or 1
                local at=x and y and x>=p.x-d and x<=p.x+d and y>=p.y-d and y<=p.y+d
                local retry=s.retry or 90
                if not at then arrived=false end
                if first or (not at and retry>0 and t%retry==0 and dt<(s.timeout or 900)) then
                    cmd,params="SetMission",{arg=s.op=="assault" and 29 or 2,cell=p.cell}
                end
            elseif first and s.op=="turn" then cmd,params="SetFacing",{value=s.dir}
            elseif first and s.op=="attack" then cmd,params="SetMission",{arg=1,other=actor[s.target].unit}
            elseif first and s.op=="guard" then cmd,params="SetMission",{arg=5} end
            if cmd then
                local _,rc=vera.action(cmd,id,params)
                if rc~=0 then retire(i,"rejected") return end
                stats.orders=stats.orders+1
            end
        end
    end
    if liveCount==0 then retire(i,"unbound") return end
    if moving and not arrived then
        if dt>=(s.timeout or 900) then retire(i,"blocked") end
        return
    end
    if s.op=="wait" and dt<s.frames then return end
    if s.op=="signal" then
        notify("signal",s.key)
        radio.signal(s.key)
    end
    if not v.steps[job.step+1] then retire(i) return end
    job.step,job.since=job.step+1,nil
end
local function play(id)
    if closed then return false end
    local i=assert(tracks[id],"unknown track")
    local v=book.tracks[i]
    local job={def=v,step=1,versions={}}
    local ready=false
    for ix,name in ipairs(v.actors) do
        local a=actor[name]
        job.versions[ix]=a.generation
        if valid(a) then ready=true end
    end
    if not ready then
        stats.abort=stats.abort+1
        Plugin.trace("unbound",i)
        notify("abort",id)
        Events.emit("finished",{id=id,stage=board.id,reason="unbound",step=0,frame=vera.frame()})
        return false
    end
    for _,name in ipairs(v.actors) do
        if locks[name] then retire(locks[name],"replaced") end
    end
    for _,name in ipairs(v.actors) do locks[name]=i end
    active[i]=job
    stats.started=stats.started+1
    Plugin.trace("play",i)
    tick(i,vera.frame())
    return true
end

-- Sensors only inspect named bindings. Remember the last observation per
-- rule so a stationary unit, a damaged building or a corpse cannot chatter.
local function sense(row)
    local r=row.def
    local a=actor[r.actor]
    if row.remaining==0 or a.unit==0 then return end
    local b=r.target and actor[r.target]
    if row.gen~=a.generation or (b and row.gen2~=b.generation) then
        row.gen,row.gen2=a.generation,b and b.generation
        row.inside,row.health=false,a.baseline
    end
    local alive=valid(a)
    local flag=false
    if r.on=="lost" then flag=not alive
    elseif not alive then return
    elseif r.on=="hurt" then
        local hp=vera.get(a.unit,"Health")
        if row.health and hp<row.health then schedule(row) end
        row.health=hp
        return
    elseif r.on=="low" then
        local max=vera.get(a.unit,"Strength") or 0
        flag=max>0 and vera.get(a.unit,"Health")*100<=max*r.percent
    elseif r.on=="near" then
        if valid(b) then
            local x,y=vera.cell_xy(vera.get(a.unit,"Cell") or 0)
            local u,v=vera.cell_xy(vera.get(b.unit,"Cell") or 0)
            if x and u then
                local dx,dy=u-x,v-y
                flag=dx*dx+dy*dy<=r.range*r.range
            end
        end
    else
        flag=within(board.marks[zones[r.zone]],vera.get(a.unit,"Cell"))
    end
    if (r.on=="leave" and row.inside and not flag) or (r.on~="leave" and flag and not row.inside) then schedule(row) end
    row.inside=flag
end
local function currentBinding(row)
    local r=row.def
    return (not r.goal or states[r.goal]=="active")
       and (not r.actor or (actor[r.actor].generation==row.binding and (r.on=="lost" or valid(actor[r.actor]))))
       and (not r.target or (actor[r.target].generation==row.neighbor and valid(actor[r.target])))
       and (not r.speaker or (actor[r.speaker].generation==row.talker and valid(actor[r.speaker])))
end
local function fire(t)
    if #pending==0 then return end
    local due,rest={},{}
    for _,row in ipairs(pending) do
        if not currentBinding(row) then row.due=nil
        elseif t>=row.due then due[#due+1]=row
        else rest[#rest+1]=row end
    end
    pending=rest
    table.sort(due,function(a,b)
        if a.due~=b.due then return a.due<b.due end
        if a.priority~=b.priority then return a.priority>b.priority end
        return a.index<b.index
    end)
    local launched={}
    for n,row in ipairs(due) do
        if closed then return end
        if n>8 then pending[#pending+1]=row
        else
            local r=row.def
            row.due=nil
            if currentBinding(row) then
                row.remaining=row.remaining-1
                row.available=t+(r.cooldown or 0)
                stats.triggers=stats.triggers+1
                Plugin.trace("trigger",row.index)
                if r.mark then layer(zones[r.mark],r.show) end
                if r.say then
                    radio.say{id=r.say,priority=row.priority,ttl=r.ttl,tag=r.goal,
                        actor=r.speaker and actor[r.speaker].unit}
                end
                if r.track then
                    local roles=book.tracks[tracks[r.track]].actors
                    local free=true
                    for _,role in ipairs(roles) do if launched[role] then free=false end end
                    if free and play(r.track) then for _,role in ipairs(roles) do launched[role]=true end end
                end
                Events.emit("reaction",{id=r.id,stage=board.id,frame=t})
            end
        end
    end
end

local function endStage()
    if closed then return false end
    closed=true
    mask=0
    active,locks,pending,actor,bindings={},{},{},{},{}
    View.set("layers",0)
    View.set("sheet",0)
    radio.bubble("")
    Plugin.trace("endStage",current)
    return true
end
local function begin(name)
    local index=assert(sheetsById[name],"unknown stage "..tostring(name))
    endStage()
    current,board=index,assert(Plugin.dataAt{"hud","sheets",index})
    assert(not board.entry or radio.hasPage(board.entry),"unknown stage entry page")
    book=assert(Plugin.dataAt{"act_"..name},"missing actor bank")
    local events=assert(Plugin.dataAt{"events_"..name},"missing event bank")
    zones=unique(board.marks,24)
    tracks=unique(book.tracks,32)
    unique(book.cast,32)
    unique(events,96)
    actor,bindings,byEvent,predicates,points,states={},{},{},{},{},{}
    stats={started=0,complete=0,abort=0,orders=0,triggers=0}
    for _,v in ipairs(book.cast) do
        actor[v.id]={unit=0,generation=0}
        if v.type then
            local ordinal=v.ordinal or 1
            assert(key(v.type) and number(ordinal,1,128) and (v.human==nil or type(v.human)=="boolean"),"bad actor selector")
            local list=vera.find{type=v.type,owner=v.human and vera.humans()[1] or nil,limit=ordinal}
            local unit=list and list[ordinal]
            if unit then assert(bind{id=v.id,unit=unit},"actor selected twice") end
        end
    end
    for _,g in ipairs(board.marks) do checkMark(g) end
    for _,v in ipairs(book.tracks) do checkTrack(v) end
    for i,r in ipairs(events) do
        checkEvent(r)
        local row={def=r,index=i,remaining=r.times or 1,available=0,priority=r.priority or 4}
        if sensor[r.on] then predicates[#predicates+1]=row
        else
            local tag=r.on.."/"..(r.key or "")
            if not byEvent[tag] then byEvent[tag]={} end
            local group=byEvent[tag]
            group[#group+1]=row
        end
        if r.goal then states[r.goal]=goals.get(r.goal).state end
    end
    closed=false
    View.set("sheet",index)
    View.set("layers",0)
    for i,g in ipairs(board.marks) do
        local show=(g.goal and goals.get(g.goal).state=="active") or (not g.goal and g.initial)
        if show and not g.triggerOnly then layer(i,true) end
    end
    Plugin.trace("begin",index)
    notify("start")
    return true
end
Events.listen("story.goals","changed",function(e)
    if closed or e.state==e.previous then return end
    states[e.id]=e.state
    syncGoal(e.id,e.state)
    if e.state~="active" then
        radio.withdraw(e.id)
        for i=#pending,1,-1 do
            if pending[i].def.goal==e.id then
                pending[i].due=nil
                table.remove(pending,i)
            end
        end
    end
    notify(e.state,e.id)
end)
Events.listen("story.radio","page",function(e) notify("page",e.id) end)
Events.listen("story.radio","cue",function(e) if not e.skipped then notify("cue",e.name) end end)
Plugin.provide("begin",begin)
Plugin.provide("entry",function() if not closed then return board.entry end end)
Plugin.provide("endStage",endStage)
Plugin.provide("bind",function(r) return not closed and bind(r) end)
Plugin.provide("release",function(id) return not closed and bind{id=id,unit=0} end)
Plugin.provide("unit",function(id)
    local a=not closed and actor[id]
    return valid(a) and a.unit or 0
end)
Plugin.provide("play",play)
Plugin.provide("cancel",function(id) return not closed and retire(tracks[id],"cancelled") end)
Plugin.provide("signal",function(name)
    if closed or not key(name) then return false end
    notify("signal",name)
    Events.emit("signal",{name=name})
    return true
end)
Plugin.provide("show",function(r)
    if closed or type(r.show)~="boolean" then return false end
    local g=board.marks[zones[r.id]]
    if not g or g.goal or g.triggerOnly then return false end
    layer(zones[r.id],r.show)
    return true
end)
Plugin.provide("contains",function(r)
    if closed or not live(r.unit) then return false end
    local g=board.marks[zones[r.id]]
    return g and g.kind~="route" and within(g,vera.get(r.unit,"Cell")) or false
end)
Plugin.provide("status",function()
    if not stats then return {closed=true} end
    local n=0
    for i=1,#book.tracks do if active[i] then n=n+1 end end
    return {stage=board.id,closed=closed,mask=mask,started=stats.started,orders=stats.orders,
        complete=stats.complete,abort=stats.abort,triggers=stats.triggers,pending=#pending,playing=n}
end)
function on_frame(t)
    if closed then return end
    for i=1,#book.tracks do tick(i,t) end
    if t%5==0 then for _,r in ipairs(predicates) do sense(r) end end
    fire(t)
end
