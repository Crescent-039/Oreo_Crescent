-- Register once per level. The event uses simulation time even while the camera moves.
Story.scene("wake",function()
    Story.set("relaySeen",1)
end)
Story.on("page","contact","wake")
