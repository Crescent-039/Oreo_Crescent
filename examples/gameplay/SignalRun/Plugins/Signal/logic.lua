-- A match uses a frozen projection of progress. Direct map preview and the
-- generic regression suite deliberately use the standalone training preset.
local profile=Plugin.data("flow")
local cfg=profile and profile.stats or Plugin.data("standalone")
local us,enemy,pilot,relay
local ended=false
local pulses=0
local function min(a,b) return a<b and a or b end

local function alive(id)
    return id and (vera.get(id,"Health") or 0)>0
end

local function connected()
    if not alive(pilot) or not alive(relay) or vera.get(relay,"Owner")~=us then return false end
    local d=vera.distance(vera.get(pilot,"Cell"),vera.get(relay,"Cell"))
    return d and d<=6*256
end

local function publish()
    local strength=Attributes.get(pilot,"link")
    local connectedNow=connected()
    local energy=Resources.get(us,"power")
    View.set("link",strength)
    View.set("sent",Attributes.get(pilot,"packets"))
    View.set("online",connectedNow and 1 or 0)
    View.set("offline",connectedNow and 0 or 1)
    View.set("surgeReady",connectedNow and energy>=25 and 1 or 0)
    View.set("repairReady",strength<cfg.capacity and energy>=20 and 1 or 0)
end

local function finish(winner)
    if ended then return end
    ended=true
    Mode.finish(winner)
end

local function send(count)
    local previous=Attributes.get(pilot,"packets")
    local transfer=min(count,cfg.goal-previous)
    Attributes.add(pilot,"packets",transfer)
    Mode.award(us,transfer)
    publish()
    if previous+transfer>=cfg.goal then finish(us) end
end

Commands.register("surge",{cooldown=45},function(e)
    if e.sender~=us or ended or not connected() then return false end
    if not Resources.pay(us,{power=25}) then return false end
    vera.light(vera.get(relay,"Cell"),"small")
    send(20)
end)

Commands.register("repair",{cooldown=60},function(e)
    if e.sender~=us or ended or not alive(pilot) then return false end
    local link=Attributes.get(pilot,"link")
    if link>=cfg.capacity or not Resources.pay(us,{power=20}) then return false end
    Attributes.set(pilot,"link",min(cfg.capacity,link+35+(cfg.repair or 0)))
    vera.light(vera.get(pilot,"Cell"),"small")
    publish()
end)

function on_start()
    us=assert(vera.humans()[1],"Missing pilot")
    pilot=assert(vera.find{owner=us,type="APOC"}[1],"Select a SignalRun map")
    relay=assert(vera.find{type="GAPOWR"}[1],"Missing relay")
    assert(vera.set(relay,"Owner",us)==0,"Cannot capture relay")
    local foe=assert(vera.find{type="NAHAND",viewpoint=us,where={{"Relation","==",2}}}[1],"Missing raiders")
    enemy=vera.get(foe,"Owner")
    assert(vera.set(enemy,"ControlDomains",3)==0)
    Mode.join(enemy)
    Mode.hero(us,pilot)
    Attributes.set(pilot,"link",cfg.capacity)
    Attributes.set(pilot,"packets",0)
    View.set("sector",cfg.sector)
    View.set("level",profile and profile.level or 1)
    View.set("goal",cfg.goal)
    View.set("capacity",cfg.capacity)
    View.set("rate",cfg.rate)
    View.set("strain",cfg.strain)
    publish()
end

function on_frame(tick)
    if ended or not us then return end
    if not alive(relay) or vera.get(relay,"Owner")~=us or not alive(pilot)
        or vera.get(pilot,"Owner")~=us then
        return finish(enemy)
    end
    if tick%5==0 then publish() end
    if tick<=0 or tick%15~=0 then return end
    pulses=pulses+1
    Attributes.add(pilot,"link",-cfg.strain)
    if Attributes.get(pilot,"link")==0 or pulses>=120 then return finish(enemy) end
    if cfg.wave and pulses%cfg.wave==0 then
        local raider=Mode.spawn(enemy,"MTNK",vera.cell(65,48))
        if raider and raider>0 then AI.start(raider,"raider",{goal=vera.get(relay,"Cell")}) end
    end
    if connected() then send(cfg.rate) else publish() end
end
