local Fusion = require(game.ReplicatedStorage.Libraries.Fusion)

return {
	fusion = Fusion,
	controls = { Text = "first" },
	story = function(props)
		local label = Instance.new("TextLabel")
		label.Parent = props.target
		Fusion.Observer(props.scope, props.controls.Text):onBind(function(text)
			label.Text = text
		end)
		table.insert(props.scope, function()
			label:Destroy()
		end)
	end,
}
