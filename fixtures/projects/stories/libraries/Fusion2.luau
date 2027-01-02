-- A stand-in for the tests, written for them: of what Fusion 0.2 documents, a value made in no
-- scope. What it does not have is an error to ask for.
local Fusion = {
	Value = function(first)
		local value = { now = first, heard = {} }
		function value:set(new)
			self.now = new
			for _, hear in self.heard do
				hear(new)
			end
		end
		return value
	end,
}

return setmetatable(Fusion, {
	__index = function(_, name)
		error(`{name} is not in Fusion`)
	end,
})
