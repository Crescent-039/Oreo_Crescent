-- Optional local presentation hooks. The host samples only the bindings
-- requested at load time. Changed values are delivered together, not as input.
local watched,listeners,previous,pending={},{},{},{}
local interval,pulse,sealed=0,nil,false
local voice,allowed,scene,dirty,callouts,ground=nil,{},nil,nil,nil,nil
for _,file in ipairs(voice_files) do allowed[file]=true end
function UI.onChange(binding,fn)
    assert(not sealed and type(binding)=="string" and type(fn)=="function","bad UI subscription")
    assert(#watched<24 and not listeners[binding],"duplicate or excessive UI subscription")
    watched[#watched+1]=binding
    listeners[binding]=fn
end
function UI.onUpdate(period,fn)
    assert(not sealed and not pulse and type(fn)=="function","invalid or duplicate UI timer")
    assert(type(period)=="number" and period%1==0 and period>=20 and period<=60000,"UI interval must be 20..60000 ms")
    interval,pulse=period,fn
end
function UI.voice(file)
    assert(sealed and type(file)=="string" and (file=="" or allowed[file]),"expected a WAV in game.json files or the empty string")
    voice=file
end
function UI.scene(shot)
    assert(sealed and dirty and type(shot)=="table","UI.scene requires a presentation observer")
    scene=json(shot)
end
local function layer(list,name)
    assert(sealed and dirty and type(list)=="table" and #list<=24,name.." requires a presentation observer and up to 24 records")
    local n=0
    for k in pairs(list) do
        assert(type(k)=="number" and k%1==0 and k>=1 and k<=#list,"expected a dense presentation list")
        n=n+1
    end
    assert(n==#list,"missing entry")
    return n>0 and json(list) or "[]"
end
function UI.callouts(list) callouts=layer(list,"UI.callouts") end
function UI.ground(list) ground=layer(list,"UI.ground") end
-- BattleFX stays entirely in the presentation VM. Commands are deltas,
-- never retained by a redraw. Handles cannot cross plugin boundaries.
local fx,nextFx={},0
FX={}
local function emitFx(op,handle,name,options)
    assert(sealed and #fx<64,"FX requires an observer or callback, up to 64 commands")
    local command={}
    for k,v in pairs(options or {}) do command[k]=v end
    command.op,command.handle,command.name=op,handle,name
    fx[#fx+1]=json(command)
end
function FX.spawn(name,options)
    nextFx=nextFx%2147483647+1
    emitFx("spawn",nextFx,name,options)
    return nextFx
end
function FX.update(handle,options) emitFx("update",handle,nil,options) end
function FX.stop(handle,fade) emitFx("stop",handle,nil,{fade=fade or 0}) end
function FX.signal(name,options)
    nextFx=nextFx%2147483647+1
    emitFx("signal",nextFx,name,options)
    return nextFx
end
local function withVoice(s)
    if #fx>0 then s=s:sub(1,-2)..',"fx":['..table.concat(fx,",")..']}' end
    if ground then s=s:sub(1,-2)..',"ground":'..ground..'}' end
    if callouts then s=s:sub(1,-2)..',"callouts":'..callouts..'}' end
    if scene then s=s:sub(1,-2)..',"scene":'..scene..'}' end
    if voice==nil then return s end
    return s:sub(1,-2)..',"voice":'..quote(voice)..'}'
end

-- While reacting, remember only edited controls. A typewriter tick with one
-- new glyph should not re-encode all the portraits, buttons and lists.
local setField,undo=UI.set,nil
local createWidget,clickHandler=UI.create,UI.on
function UI.create(def)
    assert(not dirty,"cannot create widgets while observing")
    return createWidget(def)
end
function UI.on(id,fn)
    assert(not dirty,"cannot register actions while observing")
    clickHandler(id,fn)
end
function UI.set(id,field,value)
    local old=by_id[id] and by_id[id][field]
    setField(id,field,value)
    if dirty and old~=value then
        dirty[id]=true
        undo[#undo+1]={id,field,old}
    end
end
local function begin_ui()
    sealed=true
    local result=snapshot()
    if #watched==0 and not pulse then return result end
    return result:sub(1,-2)..',"watch":'..(#watched>0 and json(watched) or "[]")..
        ',"interval":'..tostring(interval)..'}'
end
local input=_ui_event
function _ui_event(id,a,b,c,d,e)
    if id=="@value" then
        pending[a]=b
        return ""
    end
    fx={}
    voice,scene,callouts,ground=nil,nil,nil,nil
    if id=="@rollback" then
        for i=#(undo or {}),1,-1 do
            local item=undo[i]
            setField(item[1],item[2],item[3])
        end
        dirty,undo=nil,nil
        return ""
    end
    undo=nil
    if id~="@refresh" then return withVoice(input(id,a,b,c,d,e)) end
    local ctx={ms=a,frame=b,house=c,selection=d}
    local count=#nodes
    dirty,undo={},{}
    for i,binding in ipairs(watched) do
        local v=pending[i]
        if v~=nil then
            assert(listeners[binding](v,previous[i],ctx)==nil,"UI observer cannot submit commands")
            previous[i],pending[i]=v,nil
        end
    end
    if e==1 then assert(pulse(ctx)==nil,"UI timer cannot submit commands") end
    assert(#nodes==count,"UI observers may only update existing widgets")
    local delta={}
    for _,n in ipairs(nodes) do
        if dirty[n.id] then delta[#delta+1]=n end
    end
    dirty=nil
    if #delta==0 and voice==nil and scene==nil and callouts==nil and ground==nil and #fx==0 then return "" end
    return withVoice('{"nodes":'..(#delta==0 and "[]" or json(delta))..'}')
end
