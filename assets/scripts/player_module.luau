-- The default player module: how a place's own scripts stop the default controls and start
-- them again. Original work.
--
--     local controls = require(PlayerScripts.PlayerModule):GetControls()
--     controls:Disable()

local enabled = true
local moving = Vector3.zero

local controls = {}

-- The default controls walk the character, or no longer do with false.
function controls:Enable(on: boolean?)
	enabled = on ~= false
end

function controls:Disable()
	enabled = false
end

-- Where the player asks to go: X to the right and Z back, seen from the camera, or from
-- the vehicle the character drives.
function controls:GetMoveVector(): Vector3
	return moving
end

-- For the control script: whether it is to walk the character, and what it is asked for.
function controls:IsEnabled(): boolean
	return enabled
end

function controls:Tell(way: Vector3)
	moving = way
end

local module = {}

function module:GetControls()
	return controls
end

return module
