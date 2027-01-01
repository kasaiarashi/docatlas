-- Copyright (c) 2026 Docatlas Contributors
-- Guard A behavior script (plain comments, no return).

local Math = require("/Shared/util/math.lua")
local Player = require '/Game/player.lua'
local Patch = require("/Game/Overrides/patch")
local DotMath = require("util.math")
local Net = require 'net'
local Missing = require("does.not.exist")
local prefix = "dynamic"
local Computed = require(prefix .. ".mod")

-- Runtime state exposed as a global table.
GuardState = { alert = false, timer = 0.0 }

local function reset_timer()
    GuardState.timer = 0.0
end

-- Called once when the guard spawns.
function OnStart(entity)
    reset_timer()
    Patch.apply(GuardState)
    return entity, Math, Player, DotMath, Net, Missing, Computed
end

-- Called every frame with delta time in seconds.
function OnUpdate(entity, dt)
    GuardState.timer = GuardState.timer + dt
end
