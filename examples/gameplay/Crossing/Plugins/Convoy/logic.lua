-- Three original truck references are the manifest. Neither reinforcements
-- nor the bridge patrol can ever be credited as delivered cargo.
local m=Plugin.data("mission")
local profile=Plugin.data("flow")
local supply=profile and profile.stats or Plugin.data("standalone")
local us,enemy,station,patrol,warhead,follow,span,watch
local trucks,posts={},{}
local now,route,work,depart,arrived,lost=0,0,0,nil,0,0
local ambient,stores,scout,contacts=100,0,0,0
local illuminated,blown,ending=true,false,false
local detectedAt,distance,reason,target=0,0,0,0
local lastProgress,doneAt=nil,nil
local closedAt=nil
local serviceCap,serviceCooldown=120,60
local receipt=nil
local function flag(condition) return condition and 1 or 0 end
local function alive(id) return id and (vera.get(id,"Health") or 0)>0 end
local function owned(id) return alive(id) and vera.get(id,"Owner")==us end
local function night() return ambient<=m.nightAt end
local function radius()
    if not night() then return m.sunsetRange end
    return illuminated and m.lampRange or m.darkRange
end

local function bridgeState()
    return assert(vera.get(span,"BridgeState"),"Cannot read the bridge")
end

local function bridgeChange(command)
    local _,rc=vera.action(command,span,{})
    assert(rc==0 and bridgeState()==(command=="DestroyBridge" and 2 or 1),
        "The pass has no usable bridge")
end


local function order(id,cell,other)
    local _,rc=vera.action("SetMission",id,{arg=other and 1 or 2,cell=cell,other=other})
    return rc==0
end

local function lane(id)
    return vera.cell_xy(vera.get(id,"Cell"))
end

local function onSpan(id)
    if not alive(id) then return false end
    local x,y=lane(id)
    return x>=59 and x<=71 and y>=65 and y<=67
end

local function destroyExposed(id)
    if alive(id) then
        local _,rc=vera.action("Damage",id,{id=warhead,value=5000})
        assert(rc==0,"Unable to resolve a bridge casualty")
    end
end

local function blast()
    local exposed={}
    for _,v in ipairs(trucks) do
        if not v.outcome and onSpan(v.id) then exposed[#exposed+1]=v.id end
    end
    if onSpan(patrol) then
        Plugin.trace("patrolOnDeck",patrol)
        exposed[#exposed+1]=patrol
    end
    bridgeChange("DestroyBridge")
    for _,id in ipairs(exposed) do destroyExposed(id) end
    vera.spawn_anim(span,"TWLT070",enemy)
    vera.light(span,"large")
    Plugin.trace("bridgeBroken",#exposed)
    blown=true
    if not alive(patrol) then scout=2 end
    lastProgress=now
end

local function setCruise()
    for _,v in ipairs(trucks) do
        if not v.outcome and owned(v.id) then
            Attributes.set(v.id,"drive",m.cruise)
        end
    end
end

local function inspect(v)
    if v.outcome then return end
    if not owned(v.id) then
        lost=lost+1
        v.outcome="lost"
        Plugin.trace("lost",v.id)
        return
    end
    local x,y=lane(v.id)
    if x>=80 and x<=88 and y>=65 and y<=67 then
        v.outcome="arrived"
        arrived=arrived+1
        local slot=v.path[#v.path]
        if v.goal~=vera.cell(slot[1],slot[2]) then order(v.id,vera.cell(slot[1],slot[2])) end
        Mode.award(us,1)
        Plugin.trace("arrived",v.id)
    end
end

local function begin()
    depart=now
    lastProgress=now
    for i,v in ipairs(trucks) do
        v.path=route==1 and {{86-i,68-i}} or {{53,48},{77,48},{79,60},{80,64},{86-i,68-i}}
        v.next=1
        v.due=now+(i-1)*22
        v.goal=nil
    end
    Plugin.trace("depart",route)
end

local function drive(v)
    if v.outcome or now<v.due then return end
    local waypoint=v.path[v.next]
    if not waypoint then return end
    local x,y=lane(v.id)
    local gx,gy=waypoint[1],waypoint[2]
    if (x-gx)*(x-gx)+(y-gy)*(y-gy)<=1 then
        v.next=v.next+1
        v.goal=nil
        lastProgress=now
        return
    end
    local cell=vera.cell(gx,gy)
    if v.goal~=cell or (now>=v.retry and (vera.get(v.id,"Mission")~=2 or now-v.progress>90)) then
        if order(v.id,cell) then
            v.goal=cell
            v.retry=now+40
            v.progress=now
        end
    end
    if x~=v.x or y~=v.y then
        lastProgress=now
        v.x,v.y=x,y
        v.progress=now
    end
end

-- One steady pool tied to the displayed cab. Detection and repair continue
-- to use the simulation's lamp switch, even when the vehicle is off screen.
local litVehicle
local function headlight(leader)
    local vehicle=illuminated and leader and leader.id or nil
    if vehicle~=litVehicle then
        Mode.headlight(us,vehicle)
        litVehicle=vehicle
    end
end

-- The two watch posts acquire by the current game light level and actual
-- world distance. Only after contact do their garrisons take the field.
local function alert(post,v,d)
    post.active=true
    post.target=v
    post.units={}
    contacts=contacts+1
    local why=not night() and 1 or illuminated and 2 or 3
    if contacts==1 then
        detectedAt,distance,reason,target=now,d,why,v.id
    end
    Plugin.trace("post",post.id)
    Plugin.trace("rangeCells",radius())
    Plugin.trace("contactLeptons",d)
    Plugin.trace(why==2 and "headlights" or why==3 and "nearby" or "dusk",v.id)
    vera.light(post.id,"small")
    for _,entry in ipairs(post.patrol) do
        local unit=Mode.spawn(enemy,entry[1],vera.cell(entry[2],entry[3]))
        if unit and unit>0 and order(unit,nil,v.id) then
            post.units[#post.units+1]=unit
            Plugin.trace("interceptor",unit)
        end
    end
end

local function checkPosts()
    for _,post in ipairs(posts) do
        if post.active and post.target.outcome and alive(post.id) then
            for _,v in ipairs(trucks) do
                if not v.outcome and vera.distance(vera.get(post.id,"Cell"),vera.get(v.id,"Cell"))<=radius()*256 then
                    post.target=v
                    for _,unit in ipairs(post.units) do
                        if alive(unit) and order(unit,nil,v.id) then Plugin.trace("redirect",v.id) end
                    end
                    break
                end
            end
        elseif not post.active and alive(post.id) then
            local origin=vera.get(post.id,"Cell")
            for _,v in ipairs(trucks) do
                if not v.outcome then
                    local d=vera.distance(origin,vera.get(v.id,"Cell"))
                    if d and d<=radius()*256 then
                        alert(post,v,d)
                        break
                    end
                end
            end
        end
    end
end

-- The road bends twice. Bearings in the HUD follow the isometric projection.
-- Distance follows the remaining route, not the straight line through
-- the river. Count to the first edge of the handover zone, not to the
-- parking slot inside it. This estimate never drives orders or scoring.
local function roadLeft(v)
    local x,y=lane(v.id)
    local from=vera.get(v.id,"Cell")
    local length=0
    for i=v.next,#v.path-1 do
        local stop=v.path[i]
        x,y=stop[1],stop[2]
        local cell=vera.cell(x,y)
        length=length+vera.distance(from,cell)
        from=cell
    end
    local entryX=x<80 and 80 or x>88 and 88 or x
    local entryY=y<65 and 65 or y>67 and 67 or y
    return (length+vera.distance(from,vera.cell(entryX,entryY))+255)//256
end

local function signs(open,stuck)
    local nextSign,remaining=0,0
    for _,v in ipairs(trucks) do
        if open and not v.outcome and depart then
            -- Directions track the first undelivered truck. Distance shows
            -- how far the entire convoy still has to go, including the rear.
            if nextSign==0 then
                if route==1 then
                    nextSign=lane(v.id)<71 and 1 or 5
                elseif v.next<=2 then nextSign=v.next+1
                elseif v.next<=4 then nextSign=4
                else nextSign=5 end
            end
            local left=roadLeft(v)
            if left>remaining then remaining=left end
        end
    end
    View.set("roadLeft",remaining)
    -- Keep the dispatcher on the player's sight even if this map is later
    -- played with fog. Only fixed posts enter the distance readout.
    local visible={}
    if nextSign~=0 then
        local found,_,rc=vera.find{owner=enemy,viewpoint=us,limit=64,
            where={{"Visible","==",1},{"Health",">",0}}}
        if rc==0 then
            for _,id in ipairs(found) do visible[id]=true end
        end
    end
    local axis,near,closest=0,13*256,nil
    for _,post in ipairs(posts) do
        if visible[post.id] then
            local origin=vera.get(post.id,"Cell")
            for _,v in ipairs(trucks) do
                if not v.outcome and owned(v.id) then
                    local d=vera.distance(origin,vera.get(v.id,"Cell"))
                    if d and (not closest or d<closest) then closest=d end
                end
            end
        end
        if open and post.active and not post.target.outcome then
            local id=post.target.id
            local cx,cy=lane(id)
            for _,guard in ipairs(post.units) do
                if visible[guard] then
                    local d=vera.distance(vera.get(guard,"Cell"),vera.get(id,"Cell"))
                    if d and d<near then
                        local x,y=lane(guard)
                        local dx,dy=(x-cx)-(y-cy),(x-cx)+(y-cy)
                        if dx*dx*4>dy*dy then axis=dx<0 and 1 or 2
                        else axis=dy<0 and 3 or 4 end
                        near=d
                    end
                end
            end
        end
    end
    -- Round up so the displayed distance reaches the warning radius on
    -- the same tick as the exact cell-distance test in checkPosts().
    View.set("postCells",closest and (closest+255)//256 or 0)
    View.set("showDistance",flag(closest~=nil))
    View.set("showLightHint",flag(open and closest==nil))
    for i=1,5 do View.set("sign"..i,flag(not stuck and i==nextSign)) end
    for i=1,4 do View.set("bearing"..i,flag(i==axis)) end
end

local function damaged()
    for _,v in ipairs(trucks) do
        if not v.outcome and owned(v.id) and vera.get(v.id,"Health")<v.max then return true end
    end
    return false
end

local function publish()
    -- The dispatcher can close before the simulation settles. A final
    -- truck still drives and is counted even after losses make a win
    -- impossible. Reaching the quota alone never closes the controls.
    local secure=arrived>=m.required
    local deficit=3-lost<m.required
    if arrived+lost==3 or deficit or now>=m.seconds*15 then
        closedAt=closedAt or now
    end
    local open=closedAt==nil
    local clock=closedAt or now
    local stuck=open and depart and not secure and lastProgress and now-lastProgress>130
    signs(open,stuck)
    local function stat(key,value)
        Attributes.set(station,key,value)
        View.set(key,value)
    end
    stat("required",m.required)
    stat("arrived",arrived)
    stat("lost",lost)
    stat("alive",3-arrived-lost)
    stat("route",route)
    stat("lampOn",flag(illuminated))
    stat("ambient",ambient)
    stat("detected",contacts)
    stat("range",radius())
    stat("bridge",bridgeState())
    stat("scout",scout)
    stat("stores",stores)
    stat("contactFrame",detectedAt)
    stat("contactDistance",distance)
    stat("contactReason",reason)
    stat("contactTarget",target)
    View.set("remaining",clock<m.seconds*15 and (m.seconds*15-clock+14)//15 or 0)
    View.set("dispatchOpen",flag(open))
    View.set("dispatchClosed",flag(not open))
    View.set("approach",flag(open and not blown))
    View.set("ready",flag(open and blown and route==0))
    View.set("repairing",flag(open and route==1 and not depart))
    View.set("direct",flag(open and route==1 and depart and not stuck))
    View.set("mountain",flag(open and route==2 and not stuck))
    View.set("noRoute",flag(not open and route==0))
    View.set("bridgeRoute",flag(not open and route==1))
    View.set("ridgeRoute",flag(not open and route==2))
    View.set("work",work)
    View.set("workMax",m.repairWork)
    View.set("workRate",illuminated and 2 or 1)
    local perSecond=15*(illuminated and 2 or 1)
    View.set("workSeconds",(m.repairWork-work+perSecond-1)//perSecond)
    View.set("night",flag(open and night()))
    View.set("dusk",flag(open and not night()))
    View.set("showLampOn",flag(open and illuminated))
    View.set("lampOff",flag(open and not illuminated))
    View.set("lit",flag(illuminated and night()))
    View.set("dark",flag(not illuminated and night()))
    View.set("quiet",flag(contacts==0))
    View.set("seen",flag(contacts>0))
    View.set("firstCells",(distance+255)//256)
    View.set("seenLight",flag(open and reason==2))
    View.set("seenNear",flag(open and (reason==1 or reason==3)))
    View.set("alerted",flag(not open and contacts>0))
    View.set("serviceReady",flag(open and stores>0 and damaged()))
    local travel=open and depart and not stuck and not secure
    View.set("travel",flag(travel))
    View.set("serviceHint",flag(travel and stores>0))
    View.set("emptyHint",flag(travel and stores==0))
    View.set("secure",flag(open and secure))
    View.set("finished",flag(not open and secure))
    View.set("deficit",flag(deficit))
    View.set("expired",flag(not open and not secure and not deficit))
    View.set("stuck",flag(stuck))
    View.set("heldSeconds",stuck and (now-lastProgress)//15 or 0)
    local recent=open and receipt and now<receipt.untilFrame
    local cooling=recent and stores>0
    local left=cooling and receipt.untilFrame-now or 0
    if left>serviceCooldown then left=serviceCooldown end
    View.set("coolSeconds",(left+14)//15)
    View.set("showStock",flag(open and not cooling))
    local count,total=0,0
    for i,v in ipairs(trucks) do
        local hp=owned(v.id) and vera.get(v.id,"Health") or 0
        if not v.outcome and hp>0 and hp<v.max then
            local missing=v.max-hp
            count=count+1
            total=total+(missing<serviceCap and missing or serviceCap)
        end
        -- A truck can reach the depot seconds after service. Keep its
        -- receipt beside the truck number until the total clears as well.
        View.set("gain"..i,recent and v.outcome~="lost" and receipt.gains[i] or 0)
        View.set("id"..i,v.id)
        View.set("hp"..i,hp)
        View.set("max"..i,v.max)
        View.set("active"..i,flag(open and not v.outcome))
        View.set("pending"..i,flag(not open and not v.outcome))
        View.set("arrived"..i,flag(v.outcome=="arrived"))
        View.set("lost"..i,flag(v.outcome=="lost"))
    end
    -- The same space shows a live quote, then the actual gain for one cooldown.
    View.set("servicePreview",open and depart and stores>0 and not recent and count or 0)
    View.set("serviceResult",depart and recent and receipt.count or 0)
    View.set("serviceTotal",recent and receipt.total or total)
end

-- Check the message tick as well as the last published frame. A queued
-- shortcut or a script can arrive at the deadline before on_frame runs.
local function canDispatch(e)
    return e.sender==us and not ending and not closedAt and e.frame<m.seconds*15
end

local function selectRoute(e,index)
    if not canDispatch(e) or not blown or route~=0 then return false end
    route=index
    Plugin.trace("route",index)
    if index==2 then begin() end
    publish()
end

Commands.register("repair",{},function(e) return selectRoute(e,1) end)
Commands.register("detour",{},function(e) return selectRoute(e,2) end)
Commands.register("lamp",{cooldown=10},function(e)
    if not canDispatch(e) then return false end
    illuminated=not illuminated
    Plugin.trace("lamp",flag(illuminated))
    publish()
end)

Commands.register("service",{cooldown=serviceCooldown},function(e)
    if not canDispatch(e) or stores<=0 or not damaged() then return false end
    local healed,total,gains=0,0,{}
    for i,v in ipairs(trucks) do
        local before=not v.outcome and owned(v.id) and vera.get(v.id,"Health")
        if before and before<v.max then
            local _,rc=vera.action("Heal",v.id,{value=serviceCap})
            if rc==0 then
                gains[i]=vera.get(v.id,"Health")-before
                total=total+gains[i]
                vera.light(v.id,"small")
                healed=healed+1
            end
        end
    end
    if healed==0 then return false end
    receipt={count=healed,total=total,gains=gains,untilFrame=e.frame+serviceCooldown}
    stores=stores-1
    Plugin.trace("serviced",healed)
    publish()
end)

Events.on("OnCommandRejected",function(e)
    Plugin.trace("denied."..e.name,e.sender)
end)

function on_start()
    us=assert(vera.humans()[1],"No human dispatcher")
    span=vera.cell(65,66)
    assert(bridgeState()==1,"Pass map needs an intact low bridge")
    assert(m.required>=1 and m.required<=3 and m.required%1==0,"Invalid delivery threshold")
    stores=supply.stores
    watch=assert(vera.find{type="GALITE",cell=vera.cell(59,64),width=1,height=1,limit=1}[1],"Missing bridge light")
    assert(vera.set(watch,"Owner",us)==0,"Cannot assign bridge watch")
    station=assert(vera.find{type="GAAIRC"}[1],"Missing depot")
    assert(vera.set(station,"Owner",us)==0,"Cannot assign dispatch station")
    local barracks=assert(vera.find{type="NAHAND"}[1],"Missing river post")
    local pass=assert(vera.find{type="NAPOWR"}[1],"Missing mountain post")
    enemy=vera.get(barracks,"Owner")
    assert(vera.set(enemy,"ControlDomains",3)==0)
    Mode.join(enemy)
    warhead=assert(vera.try_lookup("Warhead","AP"))
    posts={
        {id=barracks,patrol={{"HTNK",73,64},{"HTNK",73,68},{"E1",74,64}}},
        {id=pass,patrol={{"HTNK",66,47},{"HTNK",70,49},{"HTNK",72,47},{"E1",69,47}}}
    }
    local fleet=vera.find{type="TRUCKB",owner=us}
    assert(#fleet==3,"Need three distinct supply trucks")
    table.sort(fleet,function(a,b) return lane(a)>lane(b) end)
    for i,id in ipairs(fleet) do
        trucks[i]={id=id,max=vera.get(id,"Strength"),path={{59-3*i,66}},next=1,due=1}
        Plugin.trace("truck"..i,id)
    end
    patrol=assert(Mode.spawn(us,"TRUCKA",span))
    scout=flag(onSpan(patrol))
    assert(scout==1,"Missing bridge patrol")
    -- Keep the camera on a real truck. Tactical buttons are the only orders.
    Events.on("BeforeOrder",function() return false end,{type="TRUCKB"})
    Events.on("BeforeOrder",function() return false end,{target=patrol})
    Events.on("BeforeDamage",function(e)
        for _,v in ipairs(trucks) do
            if e.subject==v.id and v.outcome=="arrived" then return 0 end
        end
    end,{type="TRUCKB"})
    setCruise()
    publish()
end

function on_frame(t)
    if ending or not us then return end
    now=t
    ambient=assert(vera.get(4<<48,"AmbientLight"))
    if not blown and t>=60 then blast() end
    if route==1 and not depart then
        work=work+(illuminated and 2 or 1)
        if work>=m.repairWork then
            work=m.repairWork
            bridgeChange("RepairBridge")
            vera.light(span,"large")
            Plugin.trace("repaired",bridgeState())
            begin()
        elseif t%15==0 then vera.light(span,"small") end
    end
    local leader=nil
    for _,v in ipairs(trucks) do
        inspect(v)
        if not v.outcome then
            drive(v)
            leader=leader or v
        end
    end
    local camera=leader and leader.id
    if not depart then
        if now<35 then camera=trucks[2].id
        elseif owned(watch) then camera=watch end
    end
    if camera and follow~=camera then
        follow=camera
        Mode.hero(us,follow)
    end
    headlight(leader)
    checkPosts()
    publish()
    if arrived+lost==3 or t>=m.seconds*15 then
        doneAt=doneAt or now
        if now>=doneAt+45 or t>=m.seconds*15 then
            ending=true
            publish()
            local won=arrived>=m.required
            Plugin.trace(won and "win" or "loss",arrived)
            Mode.finish(won and us or enemy)
        end
    end
end
