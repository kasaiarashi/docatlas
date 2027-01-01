-- Copyright (c) 2026 Docatlas Contributors
-- SPDX-License-Identifier: MIT

--[[
Shared vector and scalar math helpers.
Loaded via require("util.math") or require("/Shared/util/math.lua").
]]

local M = {
    --- Ratio of circumference to diameter.
    PI = 3.14159,

    --- Nested defaults table (stays a field).
    limits = { min = -100, max = 100 },

    --- Adds two numbers using LDoc tags.
    -- @tparam number a First operand
    -- @tparam number b Second operand
    -- @treturn number Sum of a and b
    add = function(a, b)
        return a + b
    end,

    --- Bracket-keyed constructor function.
    ["end"] = function(value)
        return value
    end,
}

-- Private helper (omitted unless [lua] access includes "private").
local function clamp01(v)
    if v < 0 then return 0 end
    if v > 1 then return 1 end
    return v
end

--- Linearly interpolates between a and b.
-- @param a Start value
-- @param b End value
-- @param t Interpolation factor
-- @return Interpolated value
function M.lerp(a, b, t)
    local k = clamp01(t)
    return a + (b - a) * k
end

-- Assigned anonymous function with plain comments.
M.negate = function(x)
    return -x
end

-- Scales a vector-like receiver in place (colon method omits self).
function M:scale(factor)
    self.x = (self.x or 0) * factor
    return self
end

return M
