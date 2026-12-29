-- Only copied to an isolated authoring run. Node numbers are resolved
-- against that copy's own tables; no host handles are accepted from the UI.
Plugin.provide("inspectRehearsal",function()
    return {node=current,serial=ticket,flags=flags,untilFrame=due}
end)
Plugin.provide("navigateRehearsal",function(req)
    if running or continuation then return false end
    local n=nodes[current]
    if not n then return false end
    if req.op=="again" then
        if n.op~="line" and n.op~="choice" and n.op~="card" then return false end
        due=vera.frame()+(n.frames or 90)
        if n.op=="choice" and not n.frames then due=0 end
        -- A fresh presentation ticket replays the voice and shot. Never re-emit
        -- a page, enqueue a duplicate history entry or fire its battle events.
        ticket=ticket%268435454+1
        View.set("started",vera.frame())
        View.set("serial",ticket)
        View.set("endTick",(n.op=="choice" or n.op=="card") and due or 0)
        if n.camera and not (n.shot and n.shot.camera) then
            local c=n.camera
            vera.action(c.speed and "CenterCamera" or "JumpCamera",vera.waypoint(c.waypoint),{value=c.speed or 0})
        end
    elseif n.op=="choice" then
        if not n.options[req.option] then return false end
        choose(n,req.option)
    elseif n.op=="await" then
        signals[n.signal]=true
    elseif n.next then advance(n.next,false)
    else return false end
    return true
end)

-- A cue and its following line may be consumed in the same tick. Preserve
-- both arrivals until the next boundary; never interrupt a plugin mid-call.
local baseIndex,baseFrame,visited=index,on_frame,{}
index=function(id)
    local i=baseIndex(id)
    if running then
        visited[i]=vera.frame()
        View.set("visit"..i,1)
    end
    return i
end
function on_frame(t)
    for i,time in pairs(visited) do
        if time<t then View.set("visit"..i,nil) visited[i]=nil end
    end
    baseFrame(t)
end
