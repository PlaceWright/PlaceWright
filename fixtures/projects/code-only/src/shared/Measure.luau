-- Measures what the world holds.
local Measure = {}

function Measure.parts(): number
	local parts = 0
	for _, instance in workspace:GetDescendants() do
		if instance:IsA("BasePart") then
			parts += 1
		end
	end
	return parts
end

return Measure
