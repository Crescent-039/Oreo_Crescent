-- These controls are reused, independent of the number of story nodes.
local book=UI.content
local log,faces={},{}
local serial,page,reading,automatic,deadline=0,0,0,false,0
local since,delay,body,shown=0,book.typingMs or 40,{},0
local instant=delay==0
local lineVoice=""
local frameMs=book.frameMs or 32
local card=false
local titleParts={"slate","slateSide","slateTop","slateTitle","slateBody","slateTrack","slateTime"}
local frame={"surface","glass","edge","nameBar","speaker","station","channel","rule","line1","line2","line3"}
local function visible(id,on) UI.set(id,"hidden",not on) end
local function text(id,s) UI.set(id,"text",s) end
local ids={}
for id in pairs(book.cast) do ids[#ids+1]=id end
table.sort(ids)
for _,id in ipairs(ids) do
    local c=book.cast[id]
    if c.portrait then
        faces[id]=c.portrait
    end
end
UI.create{id="callSign",kind="label",anchor="bottom",x=-289,y=90,w=112,h=40,color="#09212D",hidden=true}

-- A reusable location slate. Its progress is tied to the simulation clock.
local function title(n)
    card=n and n.op=="card" or false
    for _,key in ipairs(titleParts) do visible(key,card) end
    if not card then return end
    text("slateTop",n.caption)
    text("slateTitle",n.title)
    text("slateBody",n.text)
    UI.set("slateTime","w",1)
end
local function write(count)
    if shown==count then return end
    shown=count
    local pos=1
    for i=1,3 do
        local last=pos+21
        -- Do not strand Chinese terminal punctuation at the next line.
        if body[last+1] and ("，。；！？、”）："):find(body[last+1],1,true) then last=last-1 end
        local stop=last<count and last or count
        text("line"..i,pos<=stop and table.concat(body,"",pos,stop) or "")
        pos=last+1
    end
end
local function refresh()
    local entry=reading>0 and log[reading] or 0
    local n=book.nodes[entry>0 and entry//4 or page]
    local reply=entry%4
    title(n)
    local active=n~=nil and not card
    local archived=reading>0
    local choice=active and not archived and n.op=="choice"
    local speaking=active and not archived and not choice
    for _,id in ipairs(frame) do visible(id,active) end
    for id,name in pairs(faces) do visible(name,active and reply==0 and n.who==id) end
    visible("callSign",active and (reply>0 or not faces[n.who]))
    visible("archive",not active and not card and (log[1] or 0)>0)
    lineVoice=(active and reply==0 and n.voice) or ""
    visible("replay",lineVoice~="")
    visible("history",active and not archived)
    visible("earlier",archived)
    visible("later",archived)
    visible("back",archived)
    visible("advance",speaking or (card and not n.required))
    UI.set("advance","arg",serial*8)
    UI.set("advance","text",card and "进入  J" or "继续   J")
    UI.set("advance","anchor",card and "bottom-left" or "bottom")
    UI.set("advance","y",card and 100 or 30)
    visible("autoplay",speaking)
    visible("skip",speaking and not n.required)
    visible("typing",speaking)
    for i=1,3 do
        local id="answer"..i
        local o=choice and n.options[i]
        visible(id,o)
        if o then
            text(id,o.text)
            local width=#n.options==2 and 226 or 148
            UI.set(id,"w",width)
            UI.set(id,"x",-93+width//2+(i-1)*(width+8))
            UI.set(id,"arg",serial*8+i)
        end
    end
    body,shown={},-1
    if card then
        UI.set("advance","x",355)
        UI.set("advance","w",108)
    end
    if not active then return end
    local c=book.cast[n.who]
    local color=c.color or "#8AE8D9"
    for _,k in ipairs({"glass","nameBar","edge"}) do UI.set(k,"background",color) end
    UI.set("speaker","color",color)
    text("speaker",reply>0 and "指挥官" or c.name)
    text("callSign",reply>0 and "   指 挥 官" or c.name)
    text("station",reply>0 and "已发送的指令" or c.role)
    text("channel",archived and ("记录   0"..reading) or (choice and "等待指令" or "通话中"))
    local s=reply>0 and n.options[reply].text or n.text
    for _,code in utf8.codes(s) do body[#body+1]=utf8.char(code) end
    write((archived or instant or choice) and #body or 1)
    UI.set("earlier","disabled",(log[reading+1] or 0)==0)
    UI.set("later","disabled",reading<=1)
    UI.set("skip","arg",serial*8+4)
    UI.set("autoplay","arg",serial*8+(automatic and 0 or 1))
    text("autoplay",automatic and "自动" or "手动")
    text("typing",instant and "整句" or "逐字")
    if speaking and n.required then UI.set("advance","x",236) UI.set("advance","w",266)
    else UI.set("advance","x",284) UI.set("advance","w",170) end
end

for i=1,6 do
    UI.onChange("global.log"..i,function(value) log[i]=value end)
end
UI.onChange("global.automatic",function(v)
    automatic=v==1
    UI.set("autoplay","arg",serial*8+(automatic and 0 or 1))
    text("autoplay",automatic and "自动" or "手动")
end)
UI.onChange("global.endTick",function(v) deadline=v end)
UI.onChange("global.serial",function(v,_,ctx)
    serial,since,reading=v,ctx.ms,0
    refresh()
    UI.voice(lineVoice)
end)
UI.onChange("global.page",function(v,_,ctx)
    page,since,reading=v,ctx.ms,0
    refresh()
    UI.voice(lineVoice)
end)
UI.onUpdate(40,function(ctx)
    if page==0 or reading>0 then return end
    if card then
        local frames=book.nodes[page].frames
        local length=(ctx.frame+frames-deadline)*460//frames
        UI.set("slateTime","w",length<1 and 1 or (length>460 and 460 or length))
        return
    end
    if deadline>0 then
        local left=((deadline-ctx.frame)*frameMs+999)//1000
        text("channel","剩余  "..(left>0 and left or 0).." 秒")
    end
    if not instant and shown<#body then
        local count=1+(ctx.ms-since)//delay
        write(count<#body and count or #body)
    end
end)
local function history()
    if (log[1] or 0)>0 then reading=1 refresh() UI.voice("") end
end
UI.on("archive",history)
UI.on("replay",function() UI.voice(lineVoice) end)
UI.on("history",history)
UI.on("earlier",function()
    if (log[reading+1] or 0)>0 then reading=reading+1 refresh() UI.voice("") end
end)
UI.on("later",function()
    if reading>1 then reading=reading-1 refresh() UI.voice("") end
end)
UI.on("back",function() reading=0 refresh() write(#body) UI.voice("") end)
UI.on("typing",function()
    instant=not instant or delay==0
    text("typing",instant and "整句" or "逐字")
    write(#body)
end)
