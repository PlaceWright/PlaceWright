return function(target)
	local label = Instance.new("TextLabel")
	label.Text = tostring(workspace.CurrentCamera.ViewportSize)
	label.Parent = target
	return function()
		print("function is over")
		label:Destroy()
	end
end
