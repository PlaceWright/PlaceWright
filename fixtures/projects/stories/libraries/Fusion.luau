-- A stand-in for the tests, written for them: of what Fusion 0.3 documents, scopes and values.
local Fusion = {}

function Fusion.scoped(...)
	return setmetatable({}, { __index = ... })
end

function Fusion.doCleanup(scope)
	print("cleaned up")
	for _, last in scope do
		last()
	end
end

function Fusion.Value(scope, first)
	assert(getmetatable(scope), "a value is made in a scope")
	local value = { now = first, heard = {} }
	function value:set(new)
		self.now = new
		for _, hear in self.heard do
			hear(new)
		end
	end
	return value
end

function Fusion.Observer(_, value)
	return {
		onBind = function(_, hear)
			table.insert(value.heard, hear)
			hear(value.now)
		end,
	}
end

return Fusion
