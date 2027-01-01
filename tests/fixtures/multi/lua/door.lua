--- A door that opens and closes.
local door = {}

--- Opens the door.
---@param speed number
function door.open(speed)
  Host.log("open " .. speed)
end

return door
