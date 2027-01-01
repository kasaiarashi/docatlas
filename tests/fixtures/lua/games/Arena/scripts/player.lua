-- Arena player controller class.

---@class ArenaPlayer : Actor
---@field health number Current hit points
local Player = {}
Player.__index = Player

--- Applies damage to the player.
---@overload fun(amount: number): boolean
---@param amount number Damage amount
---@param source? string Optional damage source
---@return boolean alive True if still alive
function Player:damage(amount, source)
    self.health = self.health - amount
    return self.health > 0
end

--- Protected damage hook.
---@protected
---@param amount number
function Player:on_hit(amount)
    return amount
end

--- Package-only reset.
---@package
function Player:reset_pool() end

return Player
