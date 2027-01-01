-- Override helper resolved by the longest require_roots prefix.

local Patch = {}

-- Applies arena balance tweaks.
function Patch.apply(config)
    return config
end

return Patch
