-- One player command drives a visible pulse and a separate, explicit hit.
-- Physical cover changes the raster only. Never infer damage from the image.
local actor,receiver,player
local pulses=0

function on_start()
    player=assert(vera.humans()[1])
    local camp=assert(vera.find{type="NAHAND",viewpoint=player,where={{"Relation","==",2}}}[1])
    local rival=assert(vera.get(camp,"Owner"))
    assert(vera.set(rival,"ControlDomains",3)==0)
    actor=assert(vera.find{owner=player,type="APOC"}[1])
    Mode.hero(player,actor)
    assert(Entity.apply(actor,"Relay"))
    receiver=assert(Mode.spawn(rival,"TRUCKA",vera.cell(54,40)))
    View.set("pulses",0)
end

Events.on("OnAbilityPulse",function(e)
    if e.subject~=actor or e.name~="Pulse" then return end
    pulses=pulses+1
    Plugin.trace("fired",receiver)
    View.set("pulses",pulses)
    Timeline.play("Crossing",{actor=actor,owner=player,target=receiver})
    local _,rc=vera.action("Damage",receiver,{id=assert(vera.try_lookup("Warhead","AP")),value=29})
    assert(rc==0)
end)

-- A distinct control orders a real weapon attack through the same cover.
Commands.register("laser",{cooldown=90},function(e)
    local _,rc=vera.action("SetMission",actor,{arg=1,other=receiver})
    assert(rc==0)
    Plugin.trace("attack",receiver)
end)

Commands.register("flash",{cooldown=30},function(e)
    Timeline.play("Flash",{actor=actor,owner=player,cell=vera.cell(49,44)})
    Plugin.trace("flash",actor)
end)
