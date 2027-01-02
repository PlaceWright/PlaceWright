local React = require(game.ReplicatedStorage.Libraries.React)
local element = React.createElement

local WHITE = Color3.new(1, 1, 1)

local controls = {
	Title = { EntryType = "Control", Type = "String", ControlValue = "Shop", Order = 1 },
	Open = { EntryType = "Control", Type = "Boolean", ControlValue = true, Order = 2 },
	Back = { EntryType = "Control", Type = "Color3", ControlValue = Color3.new(0, 0, 1), Order = 3 },
	Columns = { EntryType = "Control", Type = "Slider", ControlValue = 2, Min = 1, Max = 5, Step = 1, Order = 4 },
	Side = { EntryType = "Control", Type = "Choose", List = { Enum.TextXAlignment.Left, Enum.TextXAlignment.Right }, DefIndex = 1 },
	Limits = {
		EntryType = "ControlGroup",
		Controls = { Count = { EntryType = "Control", Type = "Number", ControlValue = 3, Min = 0, Max = 9 } },
	},
}

local function Window(props)
	local now = props.controls
	local bought, buy = React.useState(0)
	local rows = {}
	for at = 1, now.Limits.Count do
		rows[`Row{at}`] = element("Frame", {
			Size = UDim2.new(1 / now.Columns, -4, 0, 20),
			Position = UDim2.new(((at - 1) % now.Columns) / now.Columns, 2, 0, 90 + 24 * ((at - 1) // now.Columns)),
			BackgroundColor3 = WHITE,
		})
	end
	rows.Title = element("TextLabel", {
		Size = UDim2.new(1, 0, 0, 30),
		Text = `{now.Title} {bought}`,
		TextColor3 = WHITE,
		BackgroundTransparency = 1,
		TextXAlignment = now.Side,
	})
	rows.Buy = element("TextButton", {
		Size = UDim2.new(0.5, 0, 0, 40),
		Position = UDim2.fromOffset(0, 40),
		Text = "Buy",
		[React.Event.Activated] = function()
			buy(function(before)
				return before + 1
			end)
		end,
	})
	rows.Name = element("TextBox", {
		Size = UDim2.new(0.5, 0, 0, 40),
		Position = UDim2.new(0.5, 0, 0, 40),
		ClearTextOnFocus = false,
		Text = "",
	})
	return element("Frame", {
		Size = UDim2.fromScale(0.5, 1),
		Visible = now.Open,
		BorderSizePixel = 0,
		BackgroundColor3 = now.Back,
	}, rows)
end

return {
	react = React,
	reactRoblox = React,
	summary = "What a player may buy",
	controls = controls,
	story = Window,
}
