-- Guard B behavior script: also defines OnStart and OnUpdate.

-- Initializes Guard B.
function OnStart(entity)
    return entity
end

-- Steps Guard B each frame.
function OnUpdate(entity, dt)
    return entity, dt
end
