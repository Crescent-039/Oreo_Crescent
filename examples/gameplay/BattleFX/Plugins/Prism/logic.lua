-- Observe native launches. Keep the rules and random stream untouched.
function on_start()
    vera.on("SuperWeaponLaunched",function(e)
        local x,y=vera.cell_xy(e.cell)
        Plugin.trace("fire_"..x.."_"..y,e.id)
    end)
end
