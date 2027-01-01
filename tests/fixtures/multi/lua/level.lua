local door = require("door")
local ZebraSwitch = require("ZebraSwitch")

--- Runs once when the level starts.
function onStart()
  door.open(1)
  ZebraSwitch.flip()
end
