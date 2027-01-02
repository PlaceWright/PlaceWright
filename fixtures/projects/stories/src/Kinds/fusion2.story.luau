local Fusion = require(game.ReplicatedStorage.Libraries.Fusion2)

return {
	fusion = Fusion,
	controls = { Text = "first" },
	story = function(props)
		assert(props.scope == nil)
		local label = Instance.new("TextLabel")
		label.Text = props.controls.Text.now
		label.Parent = props.target
		table.insert(props.controls.Text.heard, function(text)
			label.Text = text
		end)
		return label
	end,
}
