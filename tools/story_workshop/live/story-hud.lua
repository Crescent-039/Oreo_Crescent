-- Visual material is resolved locally. An existing weather/camera clip may
-- be edited while its original simulation start frame stays unchanged.
local start=0
UI.onChange("global.shotStart",function(frame) start=frame end)
UI.onChange("global.shotToken",function(value)
    if value%512==0 then UI.scene{mode="stop"} return end
    local def=UI.content.storyClips[value%512]
    if not def then return end
    local clip={start=start}
    for field,part in pairs(def) do clip[field]=part end
    UI.scene(clip)
end)
