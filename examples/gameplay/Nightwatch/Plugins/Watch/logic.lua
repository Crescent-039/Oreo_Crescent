-- One piece of player state drives the game, HUD and scenario tests.
local profile=Plugin.data("flow")
local cfg=profile and profile.stats or Plugin.data("standalone")
local us,enemy,pilot,core,warhead
local globalRules=4 << 48 -- global reference, payload zero
local seconds=0
local ended=false
local rows={
    [5]={"E1","E1","E1"},
    [14]={"HTNK","E1","E1"},
    [24]={"HTNK","HTNK","E1","E1"},
    [34]={"HTNK","HTNK","HTNK","E1","E1"}
}
local routes={
    {{60,46},{60,45},{60,47},{61,45},{61,47}},
    {{52,61},{51,61},{53,61},{51,62},{53,62}}
}

local function owned(id)
    return id and (vera.get(id,"Health") or 0)>0 and vera.get(id,"Owner")==us
end

local function canAct(e)
    return e.sender==us and not ended and owned(pilot) and owned(core)
end

local function drain()
    return cfg.leak-Attributes.get(pilot,"turbine")
end

local function damaged(id)
    return vera.get(id,"Health")<vera.get(id,"Strength")
end

local function needsService()
    return Attributes.get(pilot,"battery")<100 or damaged(core) or damaged(pilot)
end

local function publish()
    local parts=Resources.get(us,"parts")
    local canUpgrade=Attributes.get(pilot,"turbine")==0
    Attributes.set(pilot,"ambient",assert(vera.get(globalRules,"AmbientLight")))
    View.set("battery",Attributes.get(pilot,"battery"))
    View.set("wave",Attributes.get(pilot,"wave"))
    View.set("time",45-seconds)
    View.set("drain",drain())
    View.set("hp",vera.get(core,"Health"))
    View.set("pulseReady",parts>=24 and 1 or 0)
    View.set("serviceReady",parts>=22 and needsService() and 1 or 0)
    View.set("turbineReady",parts>=36 and canUpgrade and 1 or 0)
    View.set("stock",canUpgrade and 1 or 0)
    View.set("upgraded",canUpgrade and 0 or 1)
    View.set("critical",Attributes.get(pilot,"battery")<=30 and 1 or 0)
end

local function finish(winner)
    ended=true
    Mode.finish(winner)
end

Commands.register("turbine",{cooldown=30},function(e)
    if not canAct(e) or Attributes.get(pilot,"turbine")>0 then return false end
    if not Resources.pay(us,{parts=36}) then return false end
    Attributes.set(pilot,"turbine",1)
    vera.light(vera.get(core,"Cell"),"small")
    publish()
end)

Commands.register("service",{cooldown=90},function(e)
    if not canAct(e) or not needsService() or not Resources.pay(us,{parts=22}) then return false end
    Attributes.add(pilot,"battery",cfg.charge)
    vera.action("Heal",core,{value=180})
    vera.action("Heal",pilot,{value=150})
    vera.light(vera.get(core,"Cell"),"small")
    publish()
end)

Commands.register("pulse",{cooldown=105},function(e)
    if not canAct(e) or not Resources.pay(us,{parts=24}) then return false end
    local point=vera.get(core,"Cell")
    local targets=vera.find{viewpoint=us,cell=point,radius=9*256,limit=64,
        where={{"Relation","==",2},{"Health",">",0}}}
    for _,id in ipairs(targets) do
        if (vera.get(id,"Health") or 0)>0 then
            vera.action("Damage",id,{id=warhead,value=275})
        end
    end
    Attributes.add(pilot,"discharges",1)
    vera.light(point,"small")
    Attributes.add(pilot,"hits",#targets)
    Plugin.trace("pulseTargets",#targets)
    publish()
end)

local function wave(group)
    local lane,rc=vera.random(1,2)
    assert(rc==0,"No synchronized lane")
    local first=routes[lane]
    Attributes.add(pilot,"wave",1)
    View.set("east",lane==1 and 1 or 0)
    View.set("south",lane==2 and 1 or 0)
    View.set("quiet",0)
    for i,kind in ipairs(group) do
        local point=first[i]
        local unit=Mode.spawn(enemy,kind,vera.cell(point[1],point[2]))
        if unit and unit>0 then
            AI.start(unit,"raider",{goal=vera.get(core,"Cell")})
            Attributes.add(pilot,"arrivals",1)
        end
    end
    Plugin.trace("waveLane",lane)
end

function on_start()
    us=assert(vera.humans()[1],"Missing player")
    pilot=assert(vera.find{owner=us,type="APOC"}[1],"Missing guard")
    core=assert(vera.find{type="GAPOWR"}[1],"Missing power station")
    local gun=assert(vera.find{type="GAPILL"}[1],"Missing outpost")
    assert(vera.set(core,"Owner",us)==0 and vera.set(gun,"Owner",us)==0,"Capture failed")
    local camp=assert(vera.find{type="NAHAND",viewpoint=us,where={{"Relation","==",2}}}[1],"Missing camp")
    enemy=vera.get(camp,"Owner")
    assert(vera.set(enemy,"ControlDomains",3)==0)
    warhead=assert(vera.try_lookup("Warhead","AP"))
    Mode.join(enemy)
    Mode.hero(us,pilot)
    View.set("hpMax",vera.get(core,"Strength"))
    View.set("capacity",100)
    View.set("quiet",1)
    publish()
end

function on_frame(t)
    if ended or not us then return end
    if not owned(pilot) or not owned(core) then return finish(enemy) end
    if t>0 and t%15==0 then
        seconds=seconds+1
        Attributes.add(pilot,"battery",-drain())
        if Attributes.get(pilot,"battery")==0 then return finish(enemy) end
        if rows[seconds] then wave(rows[seconds]) end
        if seconds>=45 then return finish(us) end
    end
    if t%5==0 then publish() end
end
