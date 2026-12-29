-- Isolated trial input. Honor the authored delay, cooldown and quotas.
Plugin.provide("testEvent",function(i)
    if closed or not predicates then return false end
    for _,row in ipairs(predicates) do
        if row.index==i and not row.due then schedule(row) return row.due~=nil end
    end
    for _,group in pairs(byEvent) do
        for _,row in ipairs(group) do
            if row.index==i and not row.due then schedule(row) return row.due~=nil end
        end
    end
    return false
end)
