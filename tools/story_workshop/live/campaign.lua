-- Compiled into the existing offline owner. No file access, clock, network
-- state or mutable reference to the player's slot is exposed to Lua.
local Campaign={}
local publishCampaign,queueCampaign
do
    local spec=Plugin.data("campaignKeys") or {}
    local source=(chapterFlow and chapterFlow.story) or {}
    local values,active={},false
    local function declared(key)
        return assert(spec[key],"unknown campaign variable "..tostring(key))
    end
    local function valid(key,value)
        local row=declared(key)
        if type(row.default)=="boolean" then
            assert(type(value)=="boolean","campaign flag expected "..key)
        else
            assert(type(value)=="number" and value%1==0 and value>=row.min and value<=row.max,
                "campaign integer outside bounds "..key)
        end
        return value
    end
    local function store(key,value)
        values[key]=valid(key,value)
        local n=value
        if type(n)=="boolean" then n=n and 1 or 0 end
        if active then View.set("story."..key,n) end
        return value
    end
    for key,row in pairs(spec) do
        local value=source[key]
        if value==nil then value=row.default end
        store(key,value)
    end
    publishCampaign=function()
        active=true
        for key,value in pairs(values) do store(key,value) end
    end
    function Campaign.has(key) return spec[key]~=nil end
    function Campaign.get(key)
        declared(key)
        return values[key]
    end
    function Campaign.initial(key)
        local row=declared(key)
        if source[key]~=nil then return source[key] end
        return row.default
    end
    function Campaign.replaying() return chapterFlow and chapterFlow.replay==true or false end
    function Campaign.set(key,value)
        declared(key)
        if type(value)~="function" then valid(key,value) end
        local function apply(e)
            local v=value
            if type(v)=="function" then v=v(e) end
            return store(key,v)
        end
        if queueCampaign and queueCampaign(apply) then return end
        return apply()
    end
    function Campaign.add(key,amount)
        assert(type(declared(key).default)=="number" and type(amount)=="number"
            and amount%1==0 and amount>=-2000000 and amount<=2000000,
            "bad campaign increment "..tostring(key))
        return Campaign.set(key,function() return values[key]+amount end)
    end
end
