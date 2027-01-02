local Vide = require(game.ReplicatedStorage.Libraries.Vide)

return {
	vide = Vide,
	controls = { Text = "first" },
	story = function(props)
		local label = Instance.new("TextLabel")
		Vide.effect(function()
			label.Text = props.controls.Text()
		end)
		return label
	end,
}
