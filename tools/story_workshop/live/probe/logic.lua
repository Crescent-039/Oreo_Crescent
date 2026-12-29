-- The assembler adds this plugin only to the private rehearsal directory.
local radio=Plugin.require("story.radio")
local tactics=Plugin.require("story.tactics")
local goals=Plugin.require("story.goals")
local script=Plugin.require("ice.beacon")
local channels={}
for _,k in ipairs({"nodes","goals","actors","flags","bubbles","tracks","marks","signals","clips","scripts","events","presets"}) do
    channels[k]=Plugin.data(k) or {}
end
local codes={jump="nodes",done="goals",fail="goals",restart="goals",hide="goals",bubble="bubbles",
    track="tracks",cancelTrack="tracks",mark="marks",unmark="marks",signal="signals",clip="clips",run="scripts",event="events"}
local verbs={"jump","again","next","choice","done","fail","restart","hide","bubble","track","cancelTrack",
    "mark","unmark","signal","clip","run","event","preset","skip","cancel","flag","cut"}
local actions,previous=0,{}
local function report(i,ok)
    actions=actions+1
    View.set("result",ok and i or -i)
    View.set("orders",actions)
    Plugin.trace(ok and "applied" or "refused",i)
    return true
end
local function execute(op,id,n)
    if op=="jump" then return radio.hasPage(id) and radio.interrupt(id)
    elseif op=="cut" then return radio.interrupt()
    elseif op=="next" or op=="choice" or op=="again" then return radio.navigateRehearsal{op=op,option=n}
    elseif op=="done" or op=="fail" or op=="hide" or op=="restart" then
        if not goals.has(id) then return false end
        local state=goals.get(id).state
        if (op=="done" or op=="fail") and state~="active" then goals.change{id=id,op="restart"} end
        return goals.change{id=id,op=op=="fail" and "failed" or op}
    elseif op=="track" then return tactics.play(id)
    elseif op=="cancelTrack" then return tactics.cancel(id)
    elseif op=="signal" or op=="clip" or op=="run" or op=="skip" or op=="cancel" then
        return script.rehearse{op=op,id=id}
    elseif op=="mark" or op=="unmark" then return tactics.show{id=id,show=op=="mark"}
    elseif op=="event" then return tactics.testEvent(n)
    elseif op=="bubble" then return radio.say{id=id,priority=9,ttl=90}
    elseif op=="preset" then
        local p=channels.presets[n]
        if not p then return false end
        for k,v in pairs(p.flags or {}) do radio.set{var=k,value=v} end
        for _,s in ipairs(p.steps or {}) do
            if s.op=="preset" or not execute(s.op,s.id,s.value or 0) then return false end
        end
        return radio.interrupt(p.node)
    end
    return false
end
for i,op in ipairs(verbs) do
    if op=="flag" then
        for j,key in ipairs(channels.flags) do
            Commands.register("flag"..j,{min=-2147483647,max=2147483647},function(e)
                return report(i,radio.set{var=key,value=e.arg})
            end)
        end
    else
        local list=codes[op] and channels[codes[op]]
        Commands.register(op,{min=0,max=10000},function(e)
            local id=list and list[e.arg]
            if list and not id then return report(i,false) end
            return report(i,execute(op,id,e.arg))
        end)
    end
end
local function put(name,value)
    if previous[name]~=value then
        View.set(name,value)
        previous[name]=value
    end
end
function on_frame(t)
    local r=radio.inspectRehearsal()
    local b=tactics.status()
    put("node",r.node)
    put("ticket",r.serial)
    put("untilFrame",r.untilFrame)
    put("events",b.triggers or 0)
    put("pending",b.pending or 0)
    put("tracks",b.playing or 0)
    put("issued",b.orders or 0)
    put("finished",b.complete or 0)
    put("cancelled",b.abort or 0)
    for i,name in ipairs(channels.flags) do put("f"..i,r.flags[name] or 0) end
    -- Throttle actor inspection. Publish only coordinates and health, never handles.
    if t%12==0 then
        for i,role in ipairs(channels.actors) do
            local unit=tactics.unit(role)
            local life=unit>0 and vera.get(unit,"Health") or 0
            local x,y=-1,-1
            if life>0 then
                local cell=vera.get(unit,"Cell")
                if cell then x,y=vera.cell_xy(cell) end
            end
            put("hp"..i,life)
            put("x"..i,x or -1)
            put("y"..i,y or -1)
        end
    end
end

-- Only the private rehearsal plugin has this verb. Resolve a declared role in
-- the current snapshot, never accept an entity handle from the authoring UI.
Commands.register("testLoss",{min=1,max=32},function(e)
    local role=channels.actors[e.arg]
    local actor=role and tactics.unit(role)
    if not actor or actor<=0 or (vera.get(actor,"Health") or 0)<=0 then return report(23,false) end
    local warhead=vera.try_lookup("Warhead","AP")
    if not warhead then return report(23,false) end
    local _,rc=vera.action("Damage",actor,{id=warhead,value=1000000})
    return report(23,rc==0)
end)
