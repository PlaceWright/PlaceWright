local React = require(game.ReplicatedStorage.Libraries.React)

return {
	react = React,
	reactRoblox = React,
	renderer = "legacy",
	controls = { Text = "first" },
	story = function(props)
		return React.createElement("TextLabel", { Text = props.controls.Text })
	end,
}
