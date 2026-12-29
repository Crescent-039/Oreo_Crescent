-- Script-only chapters don't require the station's buildings, units or timer.
-- Presentation still uses the shared Radio, Goals and Tactics plugins.
local tactics=Plugin.require("story.tactics")
local radio=Plugin.require("story.radio")
local enemy
Commands.register("pulse",{},function() return false end)
Commands.register("repair",{},function() return false end)
function on_start()
    local us=assert(vera.humans()[1],"story needs a human player")
    local selector={viewpoint=us,where={{"Relation","==",2}},limit=1}
    if chapter.enemyType then selector.type=chapter.enemyType end
    local unit=vera.find(selector)[1]
    if unit then
        enemy=vera.get(unit,"Owner")
        if enemy then Mode.join(enemy) end
    end
    tactics.begin(chapterID)
    if chapter.autoEntry~=false and tactics.entry() then radio.play(tactics.entry()) end
end
chapterEnemy=function() return enemy end
