return {
	controls = { Text = "first" },
	render = function(props)
		local label = Instance.new("TextLabel")
		label.Text = props.controls.Text
		label.Parent = props.target
		props.subscribe(function(values, infos)
			assert(infos.Text.__old == "first" and infos.Text.__new == values.Text)
			label.Text = values.Text
		end)
		return function()
			print("generic is over")
			label:Destroy()
		end
	end,
}
