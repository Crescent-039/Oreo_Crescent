-- 极地关卡共用的防区逻辑。两个关卡只传递人数、科技和决策，单位编号只活在本局。
if Campaign.has("trucks") and Story.stage~="station" then
    local us,hq,gate
    local hostile={}
    local function alive(unit)
        return unit and unit>0 and (vera.get(unit,"Health") or 0)>0
    end
    function Story.openSector()
        us=assert(vera.humans()[1])
        hq=assert(vera.find{type="YACOMD"}[1],"指挥部缺失")
        local enemy=assert(chapterEnemy(),"敌方前哨缺失")
        assert(vera.set(enemy,"ControlDomains",3)==0)
        for _,kind in ipairs({"YACOMD","YAPOWR","YAGGUN"}) do
            for _,building in ipairs(vera.find{type=kind}) do
                local cell=vera.get(building,"Cell")
                local x=cell and vera.cell_xy(cell)
                if x and x<=87 and vera.get(building,"Owner")~=us then
                    assert(vera.set(building,"Owner",us)==0)
                end
            end
        end
        gate=vera.cell(87,80)
        View.set("battle",0)
    end
    function Story.holding()
        return alive(hq) and vera.get(hq,"Owner")==us
    end
    function Story.wave(n)
        local army={"INIT","INIT","LTNK","INIT","YTNK","LTNK","BRUTE","YTNK"}
        local strength=Story.profile.stats.assault or 0
        local count=n+strength+(Campaign.get("beaconLit") and 1 or 0)
        if strength==0 then count=n end
        if count>#army then count=#army end
        for i=1,count do
            local unit=Mode.spawn(chapterEnemy(),army[i],vera.cell(95+(i-1)//3,79+(i-1)%3))
            if alive(unit) then
                hostile[#hostile+1]=unit
                AI.start(unit,"hunter",{goal=vera.get(hq,"Cell")})
            end
        end
        View.set("attackers",#hostile)
    end
    function Story.aid()
        if not Story.holding() then return end
        for _,unit in ipairs(vera.find{owner=us,cell=gate,radius=16*256,limit=32}) do
            if alive(unit) then vera.action("Heal",unit,{value=200}) end
        end
        vera.light(gate,"small")
    end
    function Story.parked()
        local n=0
        for _,id in ipairs(Story.members("fleet")) do
            if alive(id) then
                local x=vera.cell_xy(vera.get(id,"Cell"))
                if x and x<=82 then n=n+1 end
            end
        end
        return n
    end
    function Story.cease()
        for _,unit in ipairs(hostile) do
            if alive(unit) then AI.stop(unit) end
        end
    end
    function Story.stormOver()
        return not Story.holding() or Story.alive("fleet")==0 or Story.goal("hold").state=="done"
    end
    function Story.defeat()
        Story.scene("lost",function()
            Story.call(Story.cease,true)
            Story.objective("hold","failed")
            Story.objective("convoy","failed")
            Story.say("failure",true)
            Story.finish(false)
        end)
    end
end
