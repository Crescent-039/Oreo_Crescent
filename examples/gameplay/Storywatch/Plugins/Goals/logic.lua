-- Dynamic, ordered objective ledger. Each row uses one scalar view field:
-- state * 1000000 + value. UI pages and collapse state are purely local.
local book=assert(Plugin.data("hud"))
local defs=assert(book.goals)
local tick=book.frameMs or 32
assert(type(tick)=="number" and tick%1==0 and tick>=1 and tick<=1000,"invalid frame duration")
local byId,rows={},{}
local revision=0
local states={hidden=0,active=1,done=2,failed=3}
assert(#defs>=1 and #defs<=20,"expected 1..20 objective definitions")
for i,d in ipairs(defs) do
    assert(type(d.id)=="string" and #d.id<=48 and d.id:match("^[a-zA-Z][%w_.%-]*$") and not byId[d.id],"duplicate or invalid objective")
    assert(type(d.title)=="string" and #d.title>0 and (utf8.len(d.title) or 100)<=9,"objective title length")
    assert(d.kind=="main" or d.kind=="side","objective kind must be main or side")
    if d.waypoint~=nil then
        assert(type(d.waypoint)=="number" and d.waypoint%1==0 and d.waypoint>=0
               and d.waypoint<=2147483647,"invalid objective waypoint")
    end
    assert(not d.hint or #d.hint<=512,"objective hint too long")
    local m=d.max or 1
    assert(type(m)=="number" and m%1==0 and m>=1 and m<1000000,"objective max must be 1..999999")
    assert(not d.timer or (d.max and not d.manual and m<=359999),"timer needs a duration and automatic completion")
    byId[d.id]=i
    rows[i]={state="hidden",value=0,max=m}
end
local function get(id)
    return rows[assert(byId[id],"unknown objective "..tostring(id))]
end
local function change(req)
    local id,op=req.id,req.op
    local r=get(id)
    local i=byId[id]
    local d=defs[i]
    local value=req.value
    local previous,old=r.state,r.value
    if op=="start" or op=="restart" then
        if op=="start" and previous~="hidden" then return false end
        r.state="active"
        r.value=d.timer and r.max or 0
        if d.timer then r.deadline=vera.frame()+(r.max*1000+tick-1)//tick end
    elseif op=="hide" then
        r.state,r.value,r.deadline="hidden",0,nil
    elseif previous~="active" then
        return false
    elseif op=="done" or op=="failed" then
        r.state=op
        r.deadline=nil
        if op=="done" and not d.manual then r.value=d.timer and 0 or r.max end
    elseif op=="set" or op=="add" then
        assert(type(value)=="number" and value%1==0 and value>=-999999 and value<=999999,"invalid progress")
        if d.timer and not req.clock then return false end
        if op=="add" then value=r.value+value end
        r.value=value<0 and 0 or (value>r.max and r.max or value)
        if not d.manual then
            if d.timer and r.value==0 then
                r.state=d.failOnTimeout and "failed" or "done"
                r.deadline=nil
            elseif not d.timer and r.value==r.max then r.state="done" end
        end
    else
        error("unknown objective operation "..tostring(op))
    end
    if r.state~=previous or r.value~=old then
        View.set("row"..i,states[r.state]*1000000+r.value)
        revision=revision%2147483646+1
        View.set("revision",revision)
        Events.emit("changed",{id=id,state=r.state,previous=previous,value=r.value,max=r.max,frame=vera.frame()})
    end
    return true
end
Plugin.provide("change",function(req) req.clock=nil return change(req) end)
Plugin.provide("get",get)
-- The view can be folded, paged or reordered. Resolve the stable definition
-- index on the simulation side instead of accepting a cell from the HUD.
Commands.register("focus",{min=1,max=20},function(e)
    local d=defs[e.arg]
    if e.sender~=vera.humans()[1] or not d or not d.waypoint or rows[e.arg].state=="hidden" then
        return false
    end
    local point=vera.waypoint(d.waypoint)
    if not point or point<0 then return false end
    local _,rc=vera.action("JumpCamera",point,{})
    return rc==0
end)
function on_frame(t)
    for i,r in ipairs(rows) do
        if r.deadline then
            local left=((r.deadline-t)*tick+999)//1000
            if r.value~=left then change{id=defs[i].id,op="set",value=left,clock=true} end
        end
    end
end
