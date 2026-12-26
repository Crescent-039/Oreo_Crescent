-- The profile's mobile count alone also counts stationary vehicles. Require
-- an independent proof of progress and arrival for every original actor.
local pilot,human,enemy,count,lanes,idle
local trucks,orders,advanced,arrived={},0,0,0
local function lane(i)
    -- The pilot sits between the lanes. Send the front rows out first.
    local x=(count==512 and 142 or 152)-2*((i-1)//lanes)
    local y=139-lanes+2*((i-1)%lanes)
    return x,y
end

function on_start()
    human=assert(vera.humans()[1])
    pilot=assert(vera.find{type="APOC",owner=human}[1])
    local camp=assert(vera.find{type="NAHAND",viewpoint=human,where={{"Relation","==",2}}}[1])
    enemy=assert(vera.get(camp,"Owner"))
    assert(vera.set(enemy,"ControlDomains",3)==0)
    Mode.join(enemy)
    Mode.hero(human,pilot)
    count=Attributes.get(pilot,"size")
    assert(count==512 or count==2048)
    lanes=count==512 and 32 or 64
    idle=Attributes.get(pilot,"idle")==1
end

local function deploy(i)
    local x,y=lane(i)
    local origin=vera.cell(x,y)
    local id=Mode.spawn(human,"TRUCKA",origin)
    assert(id and id>0,"cannot spawn truck "..i)
    trucks[i]=id
end

local function send(i)
    local x,y=lane(i)
    assert(vera.get(trucks[i],"Cell")==vera.cell(x,y),"invalid start for truck "..i)
    if idle then return end
    local _,rc=vera.action("SetMission",trucks[i],{arg=2,cell=vera.cell(x+36,y)})
    if rc==0 then orders=orders+1 end
end

local function measure(i)
    local sx,sy=lane(i)
    local cell=vera.get(trucks[i],"Cell")
    local x,y=vera.cell_xy(cell)
    if x and x>=sx+12 then advanced=advanced+1 end
    if x==sx+36 and y==sy then arrived=arrived+1 end
end

local function batch(t,start,width,callback)
    local first=(t-start)*width+1
    -- Both supported populations fill complete batches.
    if first<1 or first>count then return end
    for i=first,first+width-1 do callback(i) end
end

function on_frame(t)
    if not pilot or t>840 then return end
    batch(t,4,32,deploy)
    batch(t,72,64,send)
    if t==105 then Attributes.set(pilot,"orders",orders) end
    if t==480 or t==800 then advanced,arrived=0,0 end
    batch(t,480,64,measure)
    batch(t,800,64,measure)
    if t==512 or t==832 then
        Attributes.set(pilot,"advanced",advanced)
        Attributes.set(pilot,"arrived",arrived)
    end
    if t==840 then
        Mode.finish(orders==count and advanced==count and arrived==count and human or enemy)
    end
end
