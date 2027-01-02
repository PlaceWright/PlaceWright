local Roact = require(game.ReplicatedStorage.Libraries.Roact)

return {
	roact = Roact,
	controls = { Text = "first" },
	story = function(props)
		return Roact.createElement("TextLabel", { Text = props.controls.Text })
	end,
}
