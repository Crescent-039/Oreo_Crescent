-- Only activity crosses from simulation. The host performs all local
-- visibility, slope projection, clipping and animation.
local sheets=UI.content.sheets
local active,bits=0,0
local function draw()
    local out={}
    local sheet=sheets[active]
    if sheet then
        for i,g in ipairs(sheet.marks) do
            if bits & (1<<(i-1))~=0 then
                out[#out+1]={id=g.id,kind=g.kind,points=g.points,radius=g.radius,
                    color=g.color,opacity=g.opacity,animated=g.animated}
            end
        end
    end
    UI.ground(out)
end
UI.onChange("global.sheet",function(v) active=v draw() end)
UI.onChange("global.layers",function(v) bits=v draw() end)
