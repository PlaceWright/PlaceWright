-- What the default scripts that show something share. The starter crate puts it before
-- each of them, on the script's own first line, so that a script's lines keep their
-- numbers: `crates/starter/src/defaults.rs`. Hence a comment here has a line of its own.
-- Original work, written against the engine's own script API.

local kit = {}

-- The colours of the core interface, as `placewright_gui::build::palette` has them.
kit.DARK = Color3.fromRGB(18, 18, 21)
kit.PANEL = Color3.fromRGB(31, 32, 37)
kit.PART = Color3.fromRGB(57, 59, 66)
kit.LIGHT = Color3.fromRGB(247, 247, 248)
kit.QUIET = Color3.fromRGB(188, 190, 200)
kit.WHITE = Color3.new(1, 1, 1)
kit.BLACK = Color3.new(0, 0, 0)

-- Whether the place leaves one part of the core interface on the screen.
function kit.isOn(which)
	local ok, on = pcall(function()
		local StarterGui = game:GetService("StarterGui")
		return StarterGui:GetCore("TopbarEnabled") and StarterGui:GetCoreGuiEnabled(which)
	end)
	return not ok or on
end

-- Rounds the corners of an object: by a share of its shorter side, and so many pixels.
function kit.round(parent, share, pixels)
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(share, pixels)
	corner.Parent = parent
end

-- A plain rectangle, in pixels.
function kit.frame(name, parent, x, y, width, height, color, transparency)
	local made = Instance.new("Frame")
	made.Name = name
	made.Position = UDim2.fromOffset(x, y)
	made.Size = UDim2.fromOffset(width, height)
	made.BackgroundColor3 = color
	made.BackgroundTransparency = transparency
	made.BorderSizePixel = 0
	made.Parent = parent
	return made
end

-- A disc about the middle of its parent, so many pixels wide.
function kit.disc(class, name, parent, size, color, transparency)
	local made = Instance.new(class)
	made.Name = name
	made.AnchorPoint = Vector2.new(0.5, 0.5)
	made.Position = UDim2.fromScale(0.5, 0.5)
	made.Size = UDim2.fromOffset(size, size)
	made.BackgroundColor3 = color
	made.BackgroundTransparency = transparency
	made.BorderSizePixel = 0
	kit.round(made, 0.5, 0)
	made.Parent = parent
	return made
end

-- A label, a button or a box with words on no ground, which has no words yet.
function kit.words(class, name, parent, font, size, color)
	local made = Instance.new(class)
	made.Name = name
	made.BackgroundTransparency = 1
	made.BorderSizePixel = 0
	made.Font = font
	made.TextColor3 = color
	made.TextSize = size
	made.Text = ""
	made.Parent = parent
	return made
end
