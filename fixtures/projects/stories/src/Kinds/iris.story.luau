local Iris = require(game.ReplicatedStorage.Libraries.Iris)

return {
	iris = Iris,
	controls = { Text = "first" },
	story = function(props)
		return Iris:Connect(function(label)
			label.Text = props.controls.Text:get()
		end)
	end,
}
