---@meta
-- Copyright (c) 2026 Docatlas Contributors
-- SPDX-License-Identifier: MIT

--- Gate API bindings exposed to scripts.
---@class engine.gate : Interactable, Lockable
---@field public state integer Current gate state
---@field protected owner_id integer Owning faction id
---@field package internal_flags integer Package-only flags
---@field private secret_token string Hidden token
gate = {}

--- Default open duration in seconds.
---@type number
gate.DEFAULT_TIME = 1.5

--- Forces the gate open by breaking its lock.
---@param entity integer Target gate entity
---@return boolean changed # True when the gate changed state
gate["break"] = function(entity) end

--- Opens the gate at the given speed.
---@overload fun(entity: integer): boolean
---@overload fun(entity: integer, speed: number, force: boolean): boolean
---@param entity integer Target gate entity
---@param speed? number Optional opening speed
---@return boolean started
---@return number duration
function gate.open(entity, speed) end

--- Legacy open helper.
---@deprecated Use gate.open instead
---@param entity integer
function gate.open_legacy(entity) end

--- Bare deprecation check without message.
---@deprecated
function gate.old_close() end

--- Protected hook for derived gate bindings.
---@protected
---@param entity integer
function gate.on_locked(entity) end

--- Package-internal diagnostic helper.
---@package
function gate.dump_state() end

--- Private helper excluded by default access.
---@private
function gate.reset_internal() end

--- A 3D point shape without a backing table.
---@class Vec3 : Vec2
---@field x number X coordinate
---@field y number Y coordinate
---@field z number Z coordinate

--- Writes formatted text to the script log.
---@param fmt string Format string
---@param ... any Format arguments
function log_msg(fmt, ...) end
