function S.rehearse(p)
    if p.op=="run" and definitions[p.id] then return emit(p.id)
    elseif p.op=="skip" then S.skip()
    elseif p.op=="cancel" then S.cancel()
    elseif p.op=="clip" and settings.scenes[p.id] then shot(p.id)
    elseif p.op=="signal" then signal(p.id)
    else return false end
    return true
end
