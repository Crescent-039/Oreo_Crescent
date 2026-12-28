-- Only this plug-in knows the units, locations and victory rules of Station 17.
local radio=Plugin.require("story.radio")
local goals=Plugin.require("story.goals")
local profile=Plugin.data("flow")
local assault=profile and profile.stats.assault or 1
local us,enemy,pilot,hq,gate,warhead
local phase,route,choice,arrivals,waves=0,0,0,0,0
local dispatch,stand,doctor,arrival,won
local trucks,hostiles={},{}
local function mark(k,v)
    if (vera.get(pilot,"Health") or 0)>0 then Attributes.set(pilot,k,v) end
    View.set(k,v)
end
local function goal(id,op,value)
    return goals.change{id=id,op=op,value=value}
end
local function stage(p)
    phase=p
    mark("phase",p)
    View.set("battle",(p==2 or p==3) and 1 or 0)
end
local function alive(unit)
    return unit and unit>0 and (vera.get(unit,"Health") or 0)>0
end
local function move(unit,x,y)
    if alive(unit) then vera.action("SetMission",unit,{arg=2,cell=vera.cell(x,y)}) end
end
local function publish()
    local power=Resources.get(us,"power")
    View.set("health",vera.get(hq,"Health") or 0)
    View.set("power",power)
    View.set("fire",power>=45 and 1 or 0)
    View.set("repair",power>=30 and 1 or 0)
end
local function available(e)
    return e.sender==us and (phase==2 or phase==3) and alive(hq)
end
Commands.register("pulse",{cooldown=120},function(e)
    if not available(e) or not Resources.pay(us,{power=45}) then return false end
    vera.light(gate,"small")
    for _,id in ipairs(hostiles) do
        if alive(id) and vera.distance(vera.get(id,"Cell"),gate)<=10*256 then
            vera.action("Damage",id,{id=warhead,value=320})
        end
    end
    if alive(pilot) then Attributes.add(pilot,"pulses",1) end
    publish()
end)
Commands.register("repair",{cooldown=90},function(e)
    if not available(e) or not Resources.pay(us,{power=30}) then return false end
    vera.light(vera.get(hq,"Cell"),"small")
    vera.action("Heal",hq,{value=300})
    for _,v in ipairs(vera.find{owner=us,cell=gate,radius=10*256,limit=48}) do
        if v~=hq and alive(v) then vera.action("Heal",v,{value=90}) end
    end
    publish()
end)
local function wave(lane,army)
    waves=waves+1
    mark("wave",waves)
    View.set("incoming",1)
    local x=lane==0 and 99 or 93
    local y=lane==0 and 80 or (lane>0 and 91 or 68)
    if assault==0 then
        army={"INIT","INIT"}
    elseif assault==2 then
        x=x-4
        army[#army+1]="HTNK"
        army[#army+1]="LTNK"
    end
    for i,kind in ipairs(army) do
        local point=vera.cell(x+(i-1)%3-1,y+(i-1)//3)
        local unit=Mode.spawn(enemy,kind,point)
        if alive(unit) then
            hostiles[#hostiles+1]=unit
            AI.start(unit,"hunter",{goal=vera.get(hq,"Cell")})
        end
    end
end
local function resolve(ok)
    if phase>=4 then return end
    won=ok
    local saved=ok and arrival and true or false
    stage(4)
    radio.bubble("")
    View.set("incoming",0)
    mark("saved",saved and 1 or 0)
    mark("outcome",ok and (saved and 1 or 2) or 3)
    for _,v in ipairs(hostiles) do
        if alive(v) then
            AI.stop(v)
            move(v,104,80)
        end
    end
    goal("hold",ok and "done" or "failed")
    goal("convoy",arrivals>=2 and "done" or "failed")
    goal("doctor",saved and "done" or "failed")
    if not ok then goal("snow","failed") end
    radio.set{var="saved",value=saved and 1 or 0}
    if ok then radio.signal("clear") else radio.interrupt("lost") end
end
local function send()
    dispatch=vera.frame()
    stage(2)
    goal("reply","hide")
    goal("hold","start")
    goal("convoy","start")
    for i,truck in ipairs(trucks) do move(truck.id,truck.x,truck.y) end
    publish()
end
local function escort()
    for i=1,2 do
        local unit=Mode.spawn(us,"LTNK",vera.cell(90,78+i))
        move(unit,92,80+i)
    end
end
local staged=false
Events.listen("story.radio","page",function(e)
    if not staged and (e.id=="contact" or e.id=="route") then
        staged=true
        goal("reply","start")
        -- Roll to the rendezvous only. The player's choice at the gate is
        -- still the sole authority for dispatch, the countdown and pursuit.
        for i,truck in ipairs(trucks) do move(truck.id,92+(i-1)*2,80) end
    end
end)
Events.listen("story.radio","cue",function(e)
    local k=e.name
    if k=="objective" then
        goals.change(e.data)
    elseif k=="light" or k=="patrol" then
        route=k=="light" and 1 or 2
        mark("route",route)
        goal("reply","done")
        if route==1 then
            for x=87,95,4 do vera.light(vera.cell(x,80),"small") end
        else
            escort()
        end
    elseif k=="dispatch" then
        send()
    elseif k=="rescue" or k=="reinforce" then
        choice=k=="rescue" and 1 or 2
        mark("choice",choice)
        if choice==1 then
            doctor=Mode.spawn(us,"TRUCKB",vera.cell(96,72))
            if alive(doctor) then
                radio.subject{slot=3,unit=doctor}
                goals.track{id="doctor",unit=doctor}
            end
            move(doctor,79,80)
        else
            goal("doctor","failed")
            Resources.add(us,"power",60)
            vera.action("Heal",hq,{value=500})
            local tank=Mode.spawn(us,"YTNK",vera.cell(87,81))
            move(tank,89,81)
        end
    elseif k=="stand" then
        stage(3)
        stand=vera.frame()
        -- After visiting the outpost or command post, hand the player back
        -- the actual defence line. Do this once, never lock the camera.
        local _,rc=vera.action("CenterCamera",vera.waypoint(4),{value=3})
        if rc~=0 then Plugin.trace("missingGateShot",4) end
        goal("snow","start")
        if assault==0 then escort() end
    elseif k=="victory" or k=="defeat" then
        local success=k=="victory" and won
        stage(success and 5 or 6)
        Mode.finish(success and us or enemy)
    end
end)
local trackedLead,entered
local function checkConvoy(t)
    local lost,lead=0,nil
    for i,truck in ipairs(trucks) do
        if not truck.safe then
            if not alive(truck.id) then
                lost=lost+1
            else
                local x=vera.cell_xy(vera.get(truck.id,"Cell"))
                -- Location beats stay in sync even if the introduction is skipped.
                if i==2 and x and x<=89 and not entered then
                    entered=true
                    radio.bubble("dispatch")
                end
                if x and x<=82 then
                    truck.safe=true
                    arrivals=arrivals+1
                    mark("arrived",arrivals)
                    goal("convoy","set",arrivals)
                    if arrivals==1 then radio.bubble("tracks") end
                    if arrivals==3 then
                        goal("convoy","done")
                        radio.bubble("close")
                    end
                else
                    lead=lead or truck.id
                    if t%90==0 then move(truck.id,truck.x,truck.y) end
                end
            end
        end
    end
    if lead~=trackedLead then
        trackedLead=lead
        goals.track{id="convoy",unit=lead or 0}
    end
    if lost>=2 then resolve(false) return end
    if doctor and not arrival then
        if not alive(doctor) then
            doctor=nil
            goal("doctor","failed")
        else
            local x=vera.cell_xy(vera.get(doctor,"Cell"))
            if x and x<=82 then
                arrival=true
                mark("saved",1)
                goal("doctor","done")
                radio.bubble("back")
            elseif t%90==0 then move(doctor,79,80) end
        end
    end
end
function on_start()
    us=assert(vera.humans()[1],"missing commander")
    pilot=assert(vera.find{owner=us,type="YTNK"}[1],"missing gattling tank")
    hq=assert(vera.find{type="YACOMD"}[1],"missing Yuri command center")
    gate=assert(vera.cell(87,80))
    warhead=assert(vera.try_lookup("Warhead","AP"))
    local camp=assert(vera.find{type="YABRCK",viewpoint=us,where={{"Relation","==",2}}}[1],"missing camp")
    enemy=assert(vera.get(camp,"Owner"))
    assert(vera.set(enemy,"ControlDomains",3)==0)
    Mode.join(enemy)
    for _,kind in ipairs({"YACOMD","YAPOWR","YAGGUN"}) do
        for _,b in ipairs(vera.find{type=kind}) do
            local x=vera.cell_xy(vera.get(b,"Cell"))
            if x and x<=87 then assert(vera.set(b,"Owner",us)==0,"failed to capture "..kind) end
        end
    end
    for i,unit in ipairs(vera.find{type="TRUCKA",owner=us}) do
        trucks[i]={id=unit,x=72+i,y=78+i}
    end
    assert(#trucks==3,"expected three convoy trucks")
    radio.subject{slot=1,unit=trucks[2].id}
    radio.subject{slot=2,unit=pilot}
    goals.track{id="reply",unit=trucks[2].id}
    goals.track{id="hold",unit=hq}
    trackedLead=trucks[1].id
    goals.track{id="convoy",unit=trackedLead}
    View.set("limit",vera.get(hq,"Strength"))
    stage(1)
    publish()
    radio.play()
end
function on_frame(t)
    if phase~=2 and phase~=3 then return end
    if not alive(hq) or vera.get(hq,"Owner")~=us then resolve(false) return end
    if t%5==0 then
        publish()
        checkConvoy(t)
        if phase>=4 then return end
    end
    local d=t-dispatch
    if d==40 then wave(-1,route==1 and {"INIT","LTNK","INIT","YTNK"} or {"INIT","INIT","LTNK"}) end
    if assault==0 and d%90==0 then
        vera.action("Heal",hq,{value=350})
        for _,v in ipairs(vera.find{owner=us,cell=gate,radius=18*256,limit=48}) do
            if v~=hq and alive(v) then vera.action("Heal",v,{value=160}) end
        end
    end
    if d==48 then radio.bubble("east") end
    if d==135 then
        goal("doctor","start")
        radio.signal("knock")
    end
    if phase==3 then
        local elapsed=t-stand
        if elapsed==25 then wave(1,{"BRUTE","INIT","BRUTE","LTNK"}) end
        if elapsed==260 then wave(0,{"YTNK","LTNK","INIT","LTNK"}) end
        if elapsed==410 then radio.bubble("push") end
        if elapsed==730 then radio.bubble("storm") end
        if elapsed==590 then wave(-1,{"LTNK","YTNK","BRUTE","LTNK","INIT"}) end
        if elapsed==860 and route==1 then wave(0,{"LTNK","LTNK","BRUTE"}) end
        if goals.get("snow").state=="done" then resolve(arrivals>=2) end
    end
end
